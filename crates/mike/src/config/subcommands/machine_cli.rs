use std::time::Duration;

use chrono::Utc;
use clap::Parser;
use uuid::Uuid;

use super::{MachineCommand, WaitOutcome, build_matches, rename, wait_for_build};
use crate::config::subcommands::machine_render::render_machines;
use crate::machine_state::join::join_as;
use crate::machine_state::{Capability, CapabilityRow};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

#[derive(Debug, Parser)]
struct TestCli {
    #[command(subcommand)]
    command: MachineCommand,
}

async fn isolated() -> anyhow::Result<Option<(TestDbHandle, PersistHandle)>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    Ok(Some((db, persist)))
}

async fn seed(persist: &PersistHandle, host: &str) -> anyhow::Result<(Uuid, PersistHandle)> {
    let machine = Uuid::new_v4();
    let own = persist.clone().as_machine(machine);
    join_as(&own, machine, host, &[]).await?;
    Ok((machine, own))
}

async fn boot(
    persist: &PersistHandle,
    machine: Uuid,
    sha: &str,
    beaten_secs_ago: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.boots
                (machine_uuid, boot_generation, db_tier, build_sha, build_version, heartbeat_at)
         VALUES ($1, $2, 'shared', $3, '0.42.0', now() - make_interval(secs => $4))",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(sha)
    .bind(beaten_secs_ago as f64)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn name_of(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<(String, String)> {
    Ok(
        sqlx::query_as("SELECT name, name_source FROM projects.machines WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_one(persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn list_shows_every_machine_with_build_up_roles_and_capabilities() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let (alpha, alpha_handle) = seed(&persist, "alpha-host").await?;
    let (beta, _) = seed(&persist, "beta-host").await?;
    boot(&persist, alpha, "4c4594bf9e1d2c3b", 5).await?;
    alpha_handle
        .record_capabilities(&[
            CapabilityRow::new(
                Capability::ClaudeCli,
                true,
                Some("/usr/bin/claude".to_owned()),
            ),
            CapabilityRow::new(
                Capability::OpenRouterKey,
                false,
                Some("no key in the environment".to_owned()),
            ),
        ])
        .await?;
    sqlx::query(
        "INSERT INTO llm.worker_leases(role, machine_uuid, heartbeat_at)
         VALUES ('memory_review', $1, now())",
    )
    .bind(alpha)
    .execute(persist.pool())
    .await?;
    sqlx::query("DELETE FROM projects.machine_capabilities WHERE machine_uuid = $1")
        .bind(beta)
        .execute(persist.pool())
        .await?;

    let text = render_machines(&persist.machines_now().await?, Utc::now());
    println!("{text}");

    let Some((alpha_text, beta_text)) = text.split_once("\n\n") else {
        anyhow::bail!("expected two machine blocks, got:\n{text}");
    };
    assert!(
        alpha_text.starts_with(&format!("alpha-host  {alpha}")),
        "{text}"
    );
    assert!(alpha_text.contains("4c4594bf9 0.42.0, booted"), "{text}");
    assert!(alpha_text.contains("up (heartbeat 5 s)"), "{text}");
    assert!(alpha_text.contains("memory_review"), "{text}");
    assert!(alpha_text.contains("/usr/bin/claude"), "{text}");
    assert!(
        alpha_text.contains("false  no key in the environment"),
        "{text}"
    );
    assert!(
        beta_text.starts_with(&format!("beta-host  {beta}")),
        "{text}"
    );
    assert!(beta_text.contains("unknown (no boot recorded)"), "{text}");
    assert!(beta_text.contains("state         down"), "{text}");
    assert!(beta_text.contains("capabilities unknown"), "{text}");
    db.cleanup().await
}

#[tokio::test]
async fn name_sets_operator_name() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let (machine, _) = seed(&persist, "rename-host").await?;
    let (_, _) = seed(&persist, "taken-host").await?;
    let key = machine.to_string();
    let first = rename(&persist, &key, "Desk Box").await?;
    assert_eq!(first, ("rename-host".to_owned(), "Desk Box".to_owned()));
    let second = rename(&persist, "desk box", "Studio").await?;
    assert_eq!(second, ("Desk Box".to_owned(), "Studio".to_owned()));
    assert_eq!(
        name_of(&persist, machine).await?,
        ("Studio".to_owned(), "operator".to_owned())
    );
    let Err(taken) = rename(&persist, &key, "TAKEN-host").await else {
        anyhow::bail!("renaming onto another machine's name was accepted");
    };
    assert!(taken.to_string().contains("already taken"), "{taken}");
    assert_eq!(name_of(&persist, machine).await?.0, "Studio");
    db.cleanup().await
}

#[tokio::test]
async fn wait_exits_1_on_timeout() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let (stale_build, _) = seed(&persist, "old-build-host").await?;
    boot(&persist, stale_build, "aaaaaaaaaaaaaaaa", 1).await?;
    let (fresh, _) = seed(&persist, "new-build-host").await?;
    boot(&persist, fresh, "bbbbbbbbbbbbbbbb", 1).await?;
    let poll = Duration::from_millis(200);

    let timed_out = wait_for_build(
        &persist,
        &stale_build.to_string(),
        "bbbbbbbbb",
        Duration::from_secs(1),
        poll,
    )
    .await;
    assert_eq!(timed_out.exit_code(), 1);
    let WaitOutcome::TimedOut(line) = &timed_out else {
        anyhow::bail!("expected a timeout, got {timed_out:?}");
    };
    assert!(line.contains("build aaaaaaaaa"), "{line}");

    let reported = wait_for_build(
        &persist,
        "new-build-host",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        Duration::from_secs(3),
        poll,
    )
    .await;
    assert_eq!(reported.exit_code(), 0, "{reported:?}");
    db.cleanup().await
}

#[test]
fn build_matches_either_prefix_and_never_empty() {
    assert!(build_matches("4c4594bf9e1d", "4c4594bf9"));
    assert!(build_matches("4c4594bf9", "4c4594bf9e1d"));
    assert!(!build_matches("4c4594bf9", "0f78f03ae"));
    assert!(!build_matches("", "4c4594bf9"));
}

#[test]
fn wait_parses_the_deploy_script_call() -> anyhow::Result<()> {
    let own = TestCli::try_parse_from([
        "machine",
        "wait",
        "--self",
        "--build",
        "4c4594bf9",
        "--timeout",
        "90",
    ])?;
    let MachineCommand::Wait(args) = own.command else {
        anyhow::bail!("expected the Wait variant");
    };
    assert!(args.target.self_machine && args.target.machine.is_none());
    assert_eq!((args.build.as_str(), args.timeout), ("4c4594bf9", 90));
    let named =
        TestCli::try_parse_from(["machine", "wait", "--machine", "deus", "--build", "abc"])?;
    let MachineCommand::Wait(args) = named.command else {
        anyhow::bail!("expected the Wait variant");
    };
    assert_eq!(args.target.machine.as_deref(), Some("deus"));
    assert_eq!(args.timeout, 180);
    assert!(
        TestCli::try_parse_from([
            "machine",
            "wait",
            "--self",
            "--machine",
            "deus",
            "--build",
            "abc"
        ])
        .is_err()
    );
    Ok(())
}
