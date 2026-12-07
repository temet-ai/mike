use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Args, Subcommand};

use super::machine_render::{render_machine, render_machines, short_sha};
use crate::config::{CliOverrides, load};
use crate::machine_state::{MachineNow, UP_LIMIT_SECS};
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) const WAIT_POLL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Subcommand)]
pub enum MachineCommand {
    List(ListArgs),
    Show(ShowArgs),
    Name(NameArgs),
    Wait(WaitArgs),
}

#[derive(Debug, Clone, Args)]
pub struct ListArgs {
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Args)]
pub struct ShowArgs {
    #[arg(value_name = "NAME_OR_UUID", conflicts_with = "self_machine")]
    pub machine: Option<String>,
    #[arg(long = "self")]
    pub self_machine: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Args)]
pub struct TargetArgs {
    #[arg(long, value_name = "NAME_OR_UUID", conflicts_with = "self_machine")]
    pub machine: Option<String>,
    #[arg(long = "self")]
    pub self_machine: bool,
}

#[derive(Debug, Clone, Args)]
pub struct NameArgs {
    pub name: String,
    #[command(flatten)]
    pub target: TargetArgs,
}

#[derive(Debug, Clone, Args)]
pub struct WaitArgs {
    #[arg(long)]
    pub build: String,
    #[command(flatten)]
    pub target: TargetArgs,
    #[arg(long, default_value_t = 180)]
    pub timeout: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WaitOutcome {
    Reported(String),
    TimedOut(String),
}

impl WaitOutcome {
    pub(super) fn exit_code(&self) -> i32 {
        match self {
            Self::Reported(_) => 0,
            Self::TimedOut(_) => 1,
        }
    }
}

async fn machine_key(named: Option<String>) -> Result<String> {
    if let Some(named) = named {
        return Ok(named);
    }
    let identity = crate::machine_identity::load_default()
        .await
        .context("could not read this machine's identity (machine.json)")?;
    Ok(identity.machine_uuid.to_string())
}

async fn database_url(cli: CliOverrides) -> Result<String> {
    let config = load::load(cli).context("failed to resolve config for mike machine")?;
    config
        .database_url
        .context("mike machine requires a database_url (set it in /settings or MIKE_DATABASE_URL)")
}

async fn read_only(cli: CliOverrides) -> Result<PersistHandle> {
    let url = database_url(cli).await?;
    PersistHandle::connect_read_only(&url)
        .await
        .context("could not connect to the database to read machine state")
}

async fn find(persist: &PersistHandle, key: &str) -> Result<MachineNow> {
    persist
        .machine_by_name_or_uuid(key)
        .await
        .context("could not read machine state")?
        .with_context(|| no_machine(key))
}

fn no_machine(key: &str) -> String {
    format!(
        "no machine named '{key}' or with that uuid in machine state; `mike machine list` shows every machine"
    )
}

pub(super) async fn list_text(persist: &PersistHandle, json: bool) -> Result<String> {
    let machines = persist
        .machines_now()
        .await
        .context("could not read machine state")?;
    if json {
        return Ok(serde_json::to_string_pretty(&machines)?);
    }
    if machines.is_empty() {
        return Ok("no machines have joined".to_owned());
    }
    Ok(render_machines(&machines, Utc::now()))
}

pub(super) async fn show_text(persist: &PersistHandle, key: &str, json: bool) -> Result<String> {
    let machine = find(persist, key).await?;
    if json {
        return Ok(serde_json::to_string_pretty(&machine)?);
    }
    Ok(render_machine(&machine, Utc::now()))
}

pub(super) async fn rename(
    persist: &PersistHandle,
    key: &str,
    new_name: &str,
) -> Result<(String, String)> {
    let wanted = new_name.trim();
    if wanted.is_empty() {
        bail!("a machine name cannot be empty (got '{new_name}')");
    }
    let machine = find(persist, key).await?;
    let machines = persist
        .machines_now()
        .await
        .context("could not read machine state")?;
    if let Some(holder) = machines.iter().find(|other| {
        other.machine_uuid != machine.machine_uuid && other.name.eq_ignore_ascii_case(wanted)
    }) {
        bail!(
            "the name '{wanted}' is already taken by machine {} (host {}); pick another name",
            holder.machine_uuid,
            holder.host_name.as_deref().unwrap_or("unknown")
        );
    }
    match persist.rename_machine(machine.machine_uuid, wanted).await {
        Ok(()) => Ok((machine.name, wanted.to_owned())),
        Err(PersistError::Database(error))
            if error
                .as_database_error()
                .is_some_and(|db| db.is_unique_violation()) =>
        {
            bail!("the name '{wanted}' is already taken by another machine; pick another name")
        }
        Err(error) => Err(error).context(format!(
            "could not rename machine {} to '{wanted}'",
            machine.machine_uuid
        )),
    }
}

pub(super) fn build_matches(seen: &str, wanted: &str) -> bool {
    let seen = seen.trim().to_ascii_lowercase();
    let wanted = wanted.trim().to_ascii_lowercase();
    !seen.is_empty()
        && !wanted.is_empty()
        && (seen.starts_with(&wanted) || wanted.starts_with(&seen))
}

fn reports(machine: &MachineNow, wanted: &str) -> bool {
    let fresh = machine
        .heartbeat_age_secs
        .is_some_and(|age| age < UP_LIMIT_SECS as f64);
    fresh
        && machine
            .build_sha
            .as_deref()
            .is_some_and(|seen| build_matches(seen, wanted))
}

fn last_seen(machine: &MachineNow) -> String {
    let build = machine.build_sha.as_deref().map_or_else(
        || "no build recorded".to_owned(),
        |sha| format!("build {}", short_sha(sha)),
    );
    let heartbeat = machine.heartbeat_age_secs.map_or_else(
        || "no heartbeat".to_owned(),
        |age| format!("heartbeat {age:.0} s old"),
    );
    format!("machine {} last showed {build}, {heartbeat}", machine.name)
}

async fn look(persist: &PersistHandle, key: &str, wanted: &str) -> Result<(), String> {
    match persist.machine_by_name_or_uuid(key).await {
        Ok(Some(machine)) if reports(&machine, wanted) => Ok(()),
        Ok(Some(machine)) => Err(last_seen(&machine)),
        Ok(None) => Err(no_machine(key)),
        Err(error) => Err(format!("could not read machine state: {error}")),
    }
}

pub(super) async fn wait_for_build(
    persist: &PersistHandle,
    key: &str,
    wanted: &str,
    timeout: Duration,
    poll: Duration,
) -> WaitOutcome {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let seen = match look(persist, key, wanted).await {
            Ok(()) => {
                return WaitOutcome::Reported(format!(
                    "machine {key} reports build {} with a fresh heartbeat",
                    short_sha(wanted)
                ));
            }
            Err(seen) => seen,
        };
        if tokio::time::Instant::now() + poll > deadline {
            return WaitOutcome::TimedOut(format!(
                "timed out after {} s waiting for build {} with a heartbeat under {UP_LIMIT_SECS} s: {seen}",
                timeout.as_secs(),
                short_sha(wanted)
            ));
        }
        tokio::time::sleep(poll).await;
    }
}

async fn run_name(args: NameArgs, cli: CliOverrides) -> Result<()> {
    let url = database_url(cli).await?;
    let persist = PersistHandle::connect_existing(&url)
        .await
        .context("could not connect to the database to rename the machine")?;
    let key = machine_key(args.target.machine).await?;
    let (old, new) = rename(&persist, &key, &args.name).await?;
    println!("renamed machine '{old}' to '{new}'");
    Ok(())
}

async fn run_wait(args: WaitArgs, cli: CliOverrides) -> Result<()> {
    let persist = read_only(cli).await?;
    let key = machine_key(args.target.machine).await?;
    let outcome = wait_for_build(
        &persist,
        &key,
        &args.build,
        Duration::from_secs(args.timeout),
        WAIT_POLL,
    )
    .await;
    match &outcome {
        WaitOutcome::Reported(line) => println!("{line}"),
        WaitOutcome::TimedOut(line) => eprintln!("{line}"),
    }
    std::process::exit(outcome.exit_code())
}

pub async fn run(command: MachineCommand, cli: CliOverrides) -> Result<()> {
    match command {
        MachineCommand::List(args) => {
            let persist = read_only(cli).await?;
            println!("{}", list_text(&persist, args.json).await?);
            Ok(())
        }
        MachineCommand::Show(args) => {
            let persist = read_only(cli).await?;
            let key = machine_key(args.machine).await?;
            println!("{}", show_text(&persist, &key, args.json).await?);
            Ok(())
        }
        MachineCommand::Name(args) => run_name(args, cli).await,
        MachineCommand::Wait(args) => run_wait(args, cli).await,
    }
}

#[cfg(test)]
#[path = "machine_cli.rs"]
mod machine_cli;
