use std::fmt::Write as _;

use anyhow::Context as _;
use clap::Args;

use crate::config::ProxyConfig;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::{CheckKind, CheckSetter, ProjectState};

#[derive(Debug, Clone, Default, Args)]
pub struct ChecksArgs {
    pub project: String,
    #[arg(long)]
    pub test: Option<String>,
    #[arg(long)]
    pub build: Option<String>,
    #[arg(long)]
    pub lint: Option<String>,
    #[arg(long, value_parser = clap::value_parser!(CheckKind))]
    pub clear: Vec<CheckKind>,
}

impl ChecksArgs {
    fn commands(&self) -> Vec<(CheckKind, &str)> {
        [
            (CheckKind::Test, self.test.as_deref()),
            (CheckKind::Build, self.build.as_deref()),
            (CheckKind::Lint, self.lint.as_deref()),
        ]
        .into_iter()
        .filter_map(|(kind, command)| command.map(|command| (kind, command)))
        .collect()
    }
}

pub async fn run(config: &ProxyConfig, args: ChecksArgs) -> anyhow::Result<()> {
    let url = config
        .database_url
        .as_deref()
        .context("mike project checks needs a database_url (MIKE_DATABASE_URL)")?;
    let handle = PersistHandle::connect_existing(url)
        .await
        .context("mike project checks: could not connect to the database")?;
    if let Ok(identity) = crate::machine_identity::load_default().await {
        handle.set_host_machine(identity.machine_uuid);
    }
    let state = apply(&handle, &args).await?;
    print!("{}", render_checks(&state));
    Ok(())
}

pub async fn apply(handle: &PersistHandle, args: &ChecksArgs) -> anyhow::Result<ProjectState> {
    let id = handle
        .select_project_id(&args.project, handle.host_machine())
        .await
        .map_err(|selection| anyhow::anyhow!("{selection}"))?;
    for kind in &args.clear {
        handle.clear_project_check(id, *kind).await?;
    }
    for (kind, command) in args.commands() {
        handle
            .set_project_check(id, kind, command, CheckSetter::Operator)
            .await?;
    }
    handle
        .project_state(id)
        .await?
        .context("the project disappeared while its checks were set")
}

pub fn render_checks(state: &ProjectState) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}  {}", state.name, state.project_uuid);
    for kind in CheckKind::ALL {
        let line = state.checks.get(kind).map_or_else(
            || "none".to_string(),
            |check| format!("{}  (set by {})", check.command, check.set_by.as_db_str()),
        );
        let _ = writeln!(out, "  {:<5}  {line}", kind.as_db_str());
    }
    out
}

#[cfg(test)]
#[path = "project_checks_db_tests.rs"]
mod db_tests;
