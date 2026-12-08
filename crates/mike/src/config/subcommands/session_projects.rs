use std::io::Write as _;

use anyhow::{Context, Result};
use clap::Args;

use crate::config::{CliOverrides, load};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::unresolved_session_backfill::BackfillReport;
use crate::workspace::checkouts::project_for_repo;
use crate::workspace::git_repo::repo_identity;

#[derive(Debug, Clone, Args)]
pub struct ResolveSessionProjectsArgs {
    #[arg(long)]
    pub execute: bool,
    #[arg(long = "rule")]
    pub rules: Vec<String>,
    #[arg(long, default_value_t = 5)]
    pub examples: usize,
}

pub(super) async fn resolve_session_projects(
    args: ResolveSessionProjectsArgs,
    cli: CliOverrides,
) -> Result<()> {
    let config =
        load::load(cli).context("failed to resolve config for resolve-session-projects")?;
    let database_url = config
        .database_url
        .as_deref()
        .context("resolve-session-projects requires a database_url (MIKE_DATABASE_URL)")?;
    let handle = PersistHandle::connect_existing(database_url)
        .await
        .context("resolve-session-projects: could not connect to the database")?;
    let machine = crate::machine_identity::load_default()
        .await
        .context("this machine has no mike identity; it places only its own sessions")?;
    handle.set_host_machine(machine.machine_uuid);
    writeln!(
        std::io::stdout().lock(),
        "placing the sessions of machine {} only",
        machine.machine_uuid
    )?;
    if args.rules.iter().any(|rule| rule == "replace") {
        return replace(&handle, args.execute).await;
    }
    let wright_project = mike_checkout_project(&handle, machine.machine_uuid).await?;
    let report = handle
        .backfill_local_sessions(wright_project, args.execute, args.examples)
        .await?;
    print_backfill(&report, args.execute);
    Ok(())
}

async fn replace(handle: &PersistHandle, execute: bool) -> Result<()> {
    let report = handle.replace_local_sessions(execute).await?;
    if execute {
        println!(
            "re-placed {} of {} stale session(s) in {} transaction(s); {} became unresolved",
            report.moved, report.proposed, report.transactions, report.unresolved
        );
    } else {
        println!(
            "{} session(s) sit in a location the placement rule would not give them; {} have no deeper location and would be placed again or become unresolved",
            report.proposed, report.unresolved
        );
        println!("dry run: nothing written; pass --execute to apply");
    }
    Ok(())
}

async fn mike_checkout_project(handle: &PersistHandle, machine: uuid::Uuid) -> Result<Option<i64>> {
    let Some(identity) = std::env::current_dir()
        .ok()
        .and_then(|dir| repo_identity(&dir))
        .filter(|identity| identity.main_root.join("crates/mike/Cargo.toml").is_file())
    else {
        println!("not run from mike's checkout: Wright engineer sessions are left out");
        return Ok(None);
    };
    Ok(project_for_repo(handle, machine, &identity).await?)
}

fn print_backfill(report: &BackfillReport, execute: bool) {
    let verb = if execute { "placed" } else { "would place" };
    println!(
        "{} of {} automatic session(s) with no location {verb}",
        report.placed, report.candidates
    );
    for (source, count) in &report.by_source {
        println!("  {count:>5}  {source}");
    }
    for (session, cwd, project) in &report.examples {
        println!("    e.g. {session}  cwd={cwd}  -> {project}");
    }
    if !execute {
        println!("dry run: nothing written; pass --execute to apply");
    }
}
