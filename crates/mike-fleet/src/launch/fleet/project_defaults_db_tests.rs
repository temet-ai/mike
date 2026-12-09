use serde_json::{Value, json};
use uuid::Uuid;

use super::definition::FleetDefinition;
use super::project_defaults::{apply, fill_from_project, record_fleet_test_command};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::location_instructions::LocationInstructions;
use crate::store::persistence::project_state::{CheckCommand, CheckKind, CheckSetter};
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_machine, seed_project,
};

struct Held {
    _db: TestDbHandle,
    persist: PersistHandle,
    machine: Uuid,
    project: i64,
    repo: String,
}

async fn held(default_branch: Option<&str>) -> anyhow::Result<Option<Held>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let persist = db.persist().await?;
    let machine = Uuid::new_v4();
    seed_machine(persist.pool(), machine).await?;
    persist.set_host_machine(machine);
    let repo = format!("/srv/project-defaults-{}/repo", machine.simple());
    let project = seed_project(persist.pool(), &repo).await?;
    let location: Uuid = sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(&repo)
    .fetch_one(persist.pool())
    .await?;
    persist
        .record_location_instructions(
            machine,
            &[LocationInstructions {
                location_uuid: location,
                default_branch: default_branch.map(str::to_owned),
                files: vec![],
            }],
        )
        .await?;
    Ok(Some(Held {
        _db: db,
        persist,
        machine,
        project,
        repo,
    }))
}

fn definition(
    repo: &str,
    branch: &str,
    test_command: &str,
) -> anyhow::Result<(Value, FleetDefinition)> {
    let value = json!({
        "repo": repo,
        "branch": branch,
        "check": {"test_command": test_command},
    });
    let parsed = FleetDefinition::from_value(&value).map_err(anyhow::Error::msg)?;
    Ok((value, parsed))
}

fn command(command: &str, set_by: CheckSetter) -> Option<CheckCommand> {
    Some(CheckCommand {
        command: command.to_owned(),
        set_by,
    })
}

#[tokio::test]
async fn fill_from_project_empty_branch_and_test_command_takes_the_projects_values()
-> anyhow::Result<()> {
    let Some(h) = held(Some("main")).await? else {
        return Ok(());
    };
    h.persist
        .set_project_check(
            h.project,
            CheckKind::Test,
            "make test",
            CheckSetter::Operator,
        )
        .await?;
    let (_, mut def) = definition(&h.repo, "", "")?;

    let filled = fill_from_project(&h.persist, h.machine, &mut def).await?;

    assert_eq!(filled, vec!["branch", "check.test_command"]);
    assert_eq!(def.branch, "main");
    assert_eq!(def.check.test_command, "make test");
    Ok(())
}

#[tokio::test]
async fn fill_from_project_named_branch_and_test_command_keeps_them() -> anyhow::Result<()> {
    let Some(h) = held(Some("main")).await? else {
        return Ok(());
    };
    h.persist
        .set_project_check(
            h.project,
            CheckKind::Test,
            "make test",
            CheckSetter::Operator,
        )
        .await?;
    let (_, mut def) = definition(&h.repo, "release", "cargo test")?;

    let filled = fill_from_project(&h.persist, h.machine, &mut def).await?;

    assert!(filled.is_empty());
    assert_eq!(def.branch, "release");
    assert_eq!(def.check.test_command, "cargo test");
    Ok(())
}

#[tokio::test]
async fn fill_from_project_location_without_a_default_branch_leaves_the_branch_empty()
-> anyhow::Result<()> {
    let Some(h) = held(None).await? else {
        return Ok(());
    };
    let (_, mut def) = definition(&h.repo, "", "")?;

    let filled = fill_from_project(&h.persist, h.machine, &mut def).await?;

    assert!(filled.is_empty());
    assert_eq!(def.branch, "");
    Ok(())
}

#[tokio::test]
async fn fill_from_project_repo_outside_every_location_fills_nothing() -> anyhow::Result<()> {
    let Some(h) = held(Some("main")).await? else {
        return Ok(());
    };
    let (_, mut def) = definition("/srv/project-defaults-elsewhere/repo", "", "")?;

    let filled = fill_from_project(&h.persist, h.machine, &mut def).await?;

    assert!(filled.is_empty());
    assert_eq!(def.branch, "");
    Ok(())
}

#[tokio::test]
async fn record_fleet_test_command_without_an_operator_command_lands_as_fleet() -> anyhow::Result<()>
{
    let Some(h) = held(Some("main")).await? else {
        return Ok(());
    };
    let (_, def) = definition(&h.repo, "main", "cargo nextest run")?;

    record_fleet_test_command(&h.persist, h.machine, &def).await?;

    let checks = h.persist.project_checks(h.project).await?;
    assert_eq!(
        checks.test,
        command("cargo nextest run", CheckSetter::Fleet)
    );
    Ok(())
}

#[tokio::test]
async fn record_fleet_test_command_over_an_operator_command_keeps_the_operators()
-> anyhow::Result<()> {
    let Some(h) = held(Some("main")).await? else {
        return Ok(());
    };
    h.persist
        .set_project_check(
            h.project,
            CheckKind::Test,
            "make test",
            CheckSetter::Operator,
        )
        .await?;
    let (_, def) = definition(&h.repo, "main", "cargo nextest run")?;

    record_fleet_test_command(&h.persist, h.machine, &def).await?;

    let checks = h.persist.project_checks(h.project).await?;
    assert_eq!(checks.test, command("make test", CheckSetter::Operator));
    Ok(())
}

#[tokio::test]
async fn apply_empty_definition_stores_the_projects_branch_and_test_command() -> anyhow::Result<()>
{
    let Some(h) = held(Some("trunk")).await? else {
        return Ok(());
    };
    h.persist
        .set_project_check(
            h.project,
            CheckKind::Test,
            "make test",
            CheckSetter::Operator,
        )
        .await?;
    let (mut value, mut def) = definition(&h.repo, "", "")?;

    let filled = apply(&h.persist, &mut value, &mut def).await?;

    assert_eq!(filled, vec!["branch", "check.test_command"]);
    assert_eq!(value["branch"], "trunk");
    assert_eq!(value["check"]["test_command"], "make test");
    assert_eq!(
        FleetDefinition::from_value(&value).map_err(anyhow::Error::msg)?,
        def
    );
    Ok(())
}

#[tokio::test]
async fn apply_declared_test_command_is_recorded_before_the_definition_is_filled()
-> anyhow::Result<()> {
    let Some(h) = held(Some("main")).await? else {
        return Ok(());
    };
    let (mut value, mut def) = definition(&h.repo, "", "cargo nextest run")?;

    let filled = apply(&h.persist, &mut value, &mut def).await?;

    assert_eq!(filled, vec!["branch"]);
    assert_eq!(value["check"]["test_command"], "cargo nextest run");
    let checks = h.persist.project_checks(h.project).await?;
    assert_eq!(
        checks.test,
        command("cargo nextest run", CheckSetter::Fleet)
    );
    Ok(())
}
