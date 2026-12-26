pub mod cli;
pub mod import;
pub mod status_evidence;
pub mod status_rules;
pub mod status_suggest;

pub use cli::{ImportArgs, ThreadArgs, ThreadCommand};

use crate::config::CliOverrides;

pub async fn run(args: ThreadArgs, overrides: CliOverrides) -> anyhow::Result<()> {
    match args.command {
        ThreadCommand::Import(import_args) => import::run(import_args, overrides).await,
    }
}
