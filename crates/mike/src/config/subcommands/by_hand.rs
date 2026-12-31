use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Subcommand};

use super::ConfigCommand;
use super::decisions::DecisionsCommand;
use super::learning::LearningCommand;
use crate::config::{CliOverrides, load};
use crate::scheduled_jobs::by_hand::{is_already_a_run_of, job_named, run_and_record, script_of};

#[derive(Debug, Clone, Subcommand)]
pub enum JobCommand {
    #[command(about = "Run a scheduled job's script now and record the run as a manual one")]
    Run(JobRunArgs),
}

#[derive(Debug, Clone, Args)]
pub struct JobRunArgs {
    #[arg(help = "The job's name, such as usage_audit")]
    pub name: String,
    #[arg(long, help = "The mike checkout that holds the job's script")]
    pub root: PathBuf,
}

fn job_of(command: &ConfigCommand) -> Option<&'static str> {
    match command {
        ConfigCommand::Learning(LearningCommand::Promote(args)) if !args.dry_run => {
            Some("learning_promote")
        }
        ConfigCommand::LearningAudit(args) if args.weekly && args.output.is_none() => {
            Some("learning_audit")
        }
        ConfigCommand::DetectLessonRelations(args) if !args.dry_run && args.project.is_none() => {
            Some("lesson_relations")
        }
        ConfigCommand::Decisions(DecisionsCommand::Loop(_)) => Some("decisions_loop"),
        ConfigCommand::Decisions(DecisionsCommand::Train) => Some("decision_model"),
        _ => None,
    }
}

fn database_url(cli: CliOverrides) -> Result<String> {
    load::load(cli)
        .context("could not read mike's configuration")?
        .database_url
        .context("no database is configured (set it in /settings or MIKE_DATABASE_URL)")
}

fn this_command() -> Result<Vec<OsString>> {
    let exe = std::env::current_exe().context("finding the mike binary failed")?;
    Ok(std::iter::once(exe.into_os_string())
        .chain(std::env::args_os().skip(1))
        .collect())
}

pub async fn run(command: ConfigCommand, cli: CliOverrides) -> Result<()> {
    if let ConfigCommand::Job(JobCommand::Run(args)) = command {
        let job = job_named(&args.name)
            .with_context(|| format!("{} is not a scheduled job", args.name))?;
        let program = script_of(job, &args.root)?;
        std::process::exit(run_and_record(job, &program, || database_url(cli)).await);
    }
    match job_of(&command).and_then(job_named) {
        Some(job) if !is_already_a_run_of(job) => {
            let program = this_command()?;
            std::process::exit(run_and_record(job, &program, || database_url(cli)).await)
        }
        _ => super::run(command, cli).await,
    }
}

#[cfg(test)]
#[path = "by_hand_tests.rs"]
mod tests;
