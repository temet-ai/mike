use super::fixture::Fixture;
use super::{CheckCommand, CheckKind, CheckSetter, InstructionFile, InstructionKind};
use crate::store::persistence::location_instructions::LocationInstructions;

fn command(command: &str, set_by: CheckSetter) -> Option<CheckCommand> {
    Some(CheckCommand {
        command: command.to_owned(),
        set_by,
    })
}

#[tokio::test]
async fn set_project_check_by_fleet_after_operator_keeps_the_operator_command() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let project = fx.project("checks-operator-first").await?;
    fx.handle
        .set_project_check(project, CheckKind::Test, "make test", CheckSetter::Operator)
        .await?;

    let written = fx
        .handle
        .set_project_check(project, CheckKind::Test, "cargo test", CheckSetter::Fleet)
        .await?;

    assert!(!written);
    let checks = fx.handle.project_checks(project).await?;
    assert_eq!(checks.test, command("make test", CheckSetter::Operator));
    Ok(())
}

#[tokio::test]
async fn set_project_check_by_operator_after_fleet_replaces_it() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("checks-fleet-first").await?;
    fx.handle
        .set_project_check(project, CheckKind::Test, "cargo test", CheckSetter::Fleet)
        .await?;
    fx.handle
        .set_project_check(
            project,
            CheckKind::Test,
            "cargo nextest",
            CheckSetter::Fleet,
        )
        .await?;
    let fleet = fx.handle.project_checks(project).await?;

    fx.handle
        .set_project_check(project, CheckKind::Test, "make test", CheckSetter::Operator)
        .await?;

    assert_eq!(fleet.test, command("cargo nextest", CheckSetter::Fleet));
    let checks = fx.handle.project_checks(project).await?;
    assert_eq!(checks.test, command("make test", CheckSetter::Operator));
    Ok(())
}

#[tokio::test]
async fn set_project_check_with_an_empty_command_is_refused() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("checks-empty").await?;

    let refused = fx
        .handle
        .set_project_check(project, CheckKind::Lint, "  ", CheckSetter::Operator)
        .await;

    assert!(refused.is_err());
    assert_eq!(fx.handle.project_checks(project).await?.lint, None);
    Ok(())
}

#[tokio::test]
async fn clear_project_check_removes_only_that_kind() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("checks-clear").await?;
    for (kind, cmd) in [(CheckKind::Build, "make"), (CheckKind::Lint, "make lint")] {
        fx.handle
            .set_project_check(project, kind, cmd, CheckSetter::Operator)
            .await?;
    }

    assert!(
        fx.handle
            .clear_project_check(project, CheckKind::Build)
            .await?
    );

    let checks = fx.handle.project_checks(project).await?;
    assert_eq!(checks.build, None);
    assert_eq!(checks.lint, command("make lint", CheckSetter::Operator));
    Ok(())
}

#[tokio::test]
async fn project_state_carries_checks_branch_and_instruction_files() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("state-facts").await?;
    let location = fx.location(project, &fx.root("state-facts")).await?;
    let file = InstructionFile {
        rel_path: "AGENTS.md".to_owned(),
        kind: InstructionKind::AgentsMd,
        sha256: "ab".repeat(32),
        bytes: 12,
    };
    fx.handle
        .record_location_instructions(
            fx.machine,
            &[LocationInstructions {
                location_uuid: location,
                default_branch: Some("main".to_owned()),
                files: vec![file.clone()],
            }],
        )
        .await?;
    fx.handle
        .set_project_check(project, CheckKind::Build, "make", CheckSetter::Operator)
        .await?;

    let state = fx
        .handle
        .project_state(project)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the project has a state"))?;

    assert_eq!(state.checks.build, command("make", CheckSetter::Operator));
    assert_eq!(state.checks.test, None);
    let held = state
        .locations
        .iter()
        .find(|held| held.location_uuid == location)
        .ok_or_else(|| anyhow::anyhow!("the location is listed"))?;
    assert_eq!(held.default_branch.as_deref(), Some("main"));
    assert_eq!(held.instruction_files, vec![file]);
    Ok(())
}
