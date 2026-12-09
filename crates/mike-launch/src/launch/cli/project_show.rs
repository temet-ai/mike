use std::fmt::Write as _;

use anyhow::Context as _;
use chrono::{DateTime, Duration, Utc};
use clap::Args;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::sessions::LocationSessions;
use crate::store::persistence::project_state::unresolved::Breakdown;
use crate::store::persistence::project_state::{
    CheckKind, LocationState, ProjectChecks, ProjectState,
};

const RECENT_PER_LOCATION: i64 = 10;

#[derive(Debug, Clone, Args)]
pub struct ShowArgs {
    pub project: Option<String>,
    #[arg(long)]
    pub unresolved: bool,
    #[arg(long)]
    pub machine: Option<String>,
    #[arg(long)]
    pub since: Option<DateTime<Utc>>,
    #[arg(long)]
    pub until: Option<DateTime<Utc>>,
}

pub async fn run(config: &ProxyConfig, args: ShowArgs) -> anyhow::Result<()> {
    let url = config
        .database_url
        .as_deref()
        .context("mike project show needs a database_url (MIKE_DATABASE_URL)")?;
    let handle = PersistHandle::connect_existing(url)
        .await
        .context("mike project show: could not connect to the database")?;
    if let Ok(identity) = crate::machine_identity::load_default().await {
        handle.set_host_machine(identity.machine_uuid);
    }
    if args.unresolved {
        let machine = unresolved_machine(&handle, args.machine.as_deref()).await?;
        let until = args.until.unwrap_or_else(Utc::now);
        let since = args.since.unwrap_or(until - Duration::days(30));
        let breakdown = handle.breakdown(machine, since, until).await?;
        return write_report(&render_breakdown(&breakdown, since, until));
    }
    let selector = args
        .project
        .context("name a project (uuid, path, or name), or pass --unresolved")?;
    let state = handle
        .select_project(&selector, handle.host_machine())
        .await
        .map_err(|selection| anyhow::anyhow!("{selection}"))?;
    let sessions = handle
        .sessions_by_location(state.id, RECENT_PER_LOCATION)
        .await?;
    write_report(&render_project(&state, &sessions))
}

fn write_report(report: &str) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    out.write_all(report.as_bytes())?;
    out.flush()?;
    Ok(())
}

async fn unresolved_machine(
    handle: &PersistHandle,
    machine: Option<&str>,
) -> anyhow::Result<Option<Uuid>> {
    match machine {
        None => Ok(handle.host_machine()),
        Some("all") => Ok(None),
        Some(name) => handle
            .machine_uuid_by_name_or_uuid(name)
            .await?
            .map(Some)
            .with_context(|| format!("no machine named {name}")),
    }
}

pub fn render_project(state: &ProjectState, sessions: &[LocationSessions]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}  {}", state.name, state.project_uuid);
    let _ = writeln!(out, "  key: {}  id: {}", state.project_path, state.id);
    let ttl = state
        .ttl_seconds
        .map_or_else(|| "default".to_string(), |s| format!("{s}s"));
    let _ = writeln!(out, "  pinned: {}  retention: {ttl}", state.pinned);
    let _ = writeln!(out, "locations:");
    for location in &state.locations {
        render_location(&mut out, location);
    }
    render_checks(&mut out, &state.checks);
    let _ = writeln!(out, "sessions:");
    for group in sessions {
        let label = match (&group.machine, &group.root) {
            (Some(machine), Some(root)) => format!("{machine}:{root}"),
            _ => "no location".to_string(),
        };
        let _ = writeln!(out, "  {label}  ({} sessions)", group.total);
        for line in &group.recent {
            let _ = writeln!(
                out,
                "    {}  {}  {}  {}",
                line.session_uuid,
                line.last_seen.format("%Y-%m-%d %H:%M"),
                line.resolution,
                line.cwd.as_deref().unwrap_or("-")
            );
        }
    }
    out
}

fn render_location(out: &mut String, location: &LocationState) {
    let flags = [
        location.gone_at.map(|_| "gone"),
        location.holds_projects.then_some("holds projects"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let _ = writeln!(
        out,
        "  {}  {}:{}{}",
        location.location_uuid,
        location.machine_name,
        location.root_path,
        if flags.is_empty() {
            String::new()
        } else {
            format!("  ({flags})")
        }
    );
    let branch = location.default_branch.as_deref().unwrap_or("none");
    let _ = writeln!(out, "    default branch: {branch}");
    let _ = writeln!(
        out,
        "    instruction files: {}",
        location.instruction_files.len()
    );
    for file in &location.instruction_files {
        let _ = writeln!(
            out,
            "      {:<9}  {}  {}",
            file.kind.as_db_str(),
            file.rel_path,
            file.sha256.get(..12).unwrap_or(&file.sha256)
        );
    }
}

fn render_checks(out: &mut String, checks: &ProjectChecks) {
    let _ = writeln!(out, "checks:");
    for kind in CheckKind::ALL {
        let line = checks.get(kind).map_or_else(
            || "none".to_string(),
            |check| format!("{}  (set by {})", check.command, check.set_by.as_db_str()),
        );
        let _ = writeln!(out, "  {:<5}  {line}", kind.as_db_str());
    }
}

pub fn render_breakdown(
    breakdown: &Breakdown,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "sessions first seen {since} to {until}");
    for row in &breakdown.rows {
        let _ = writeln!(
            out,
            "  {:<11} {:<26} {:>7}",
            row.bucket, row.reason, row.sessions
        );
    }
    let _ = writeln!(
        out,
        "misplaced: {}",
        breakdown.count("located", "misplaced")
    );
    let _ = writeln!(
        out,
        "unresolved scope rows: {}",
        breakdown.unresolved_scope.len()
    );
    for row in &breakdown.unresolved_scope {
        let _ = writeln!(
            out,
            "  {} {} {}",
            row.table_name, row.row_key, row.project_path
        );
    }
    let _ = writeln!(
        out,
        "projects with no location: {}",
        breakdown.unlocated_projects.len()
    );
    for project in &breakdown.unlocated_projects {
        let _ = writeln!(
            out,
            "  {}  {}  {}  ({} sessions)",
            project.project_uuid, project.name, project.project_path, project.sessions
        );
    }
    out
}

#[cfg(test)]
#[path = "project_show_db_tests.rs"]
mod db_tests;
