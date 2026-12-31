use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Subcommand};

use super::decisions_replay::Output;
use crate::config::CliOverrides;
use crate::llm::decisions::Question;
use crate::llm::decisions::export::ExportOf;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

#[derive(Debug, Clone, Subcommand)]
pub enum DecisionsCommand {
    Ask(DecisionsAskArgs),
    Loop(DecisionsLoopArgs),
    Export(DecisionsExportArgs),
    ImportReplay(super::decisions_import::DecisionsImportArgs),
    #[command(about = "Write what happened as training examples for the decision model")]
    TrainingSet(DecisionsTrainingSetArgs),
    #[command(about = "Write past live calls with their text, for the reader to learn from")]
    Calls(super::decisions_calls::DecisionsCallsArgs),
    #[command(about = "Write examples (JSON lines on stdin) as the texts the reader is given")]
    ReaderTexts(super::decisions_reader_texts::DecisionsReaderTextsArgs),
    #[command(about = "Record a training of the decision model and its scores")]
    ModelRun(super::decisions_model_run::DecisionsModelRunArgs),
    #[command(about = "Train the decision model on what happened since, and put it live")]
    Train,
    Replay(super::decisions_replay::DecisionsReplayArgs),
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsLoopArgs {
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsExportArgs {
    #[arg(long)]
    pub since: Option<chrono::DateTime<chrono::Utc>>,
    #[arg(long)]
    pub point: Option<String>,
    #[arg(long)]
    pub with_outcomes: bool,
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[arg(
        long,
        requires = "out",
        help = "Also write the text the model was given and what it said. Needs --out."
    )]
    pub with_text: bool,
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsTrainingSetArgs {
    #[arg(long)]
    pub point: Option<String>,
    #[arg(
        long,
        help = "One JSON line per example, with the text the model is asked. Outside a git repository."
    )]
    pub out: PathBuf,
}

async fn training_set(args: DecisionsTrainingSetArgs, cli: CliOverrides) -> Result<()> {
    let out = Output::at(&args.out, true)?;
    let persist = super::eval::connect(cli, false).await?;
    crate::decision_sources::install();
    let mut written = Vec::new();
    let told = crate::llm::decisions::learning::training_set::lines(
        &persist,
        args.point.as_deref(),
        |line| {
            written.push(serde_json::to_value(line)?);
            Ok(())
        },
    )
    .await?;
    out.write(&written)?;
    eprintln!("{told}");
    Ok(())
}

async fn decisions_loop(args: DecisionsLoopArgs, cli: CliOverrides) -> Result<()> {
    let persist = super::eval::connect(cli, true).await?;
    let now = chrono::Utc::now();
    if !args.force && !crate::steerer::decisions_loop::overdue(&persist, now).await? {
        println!("decisions_loop: a run finished in the last 24 h; scoring skipped");
        return Ok(());
    }
    let report = crate::steerer::decisions_loop::run(&persist, now).await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

async fn export(args: DecisionsExportArgs, cli: CliOverrides) -> Result<()> {
    let out = args
        .out
        .as_deref()
        .map(|path| Output::at(path, args.with_text))
        .transpose()?;
    let persist = super::eval::connect(cli, false).await?;
    let of = ExportOf {
        since: args
            .since
            .unwrap_or(chrono::DateTime::<chrono::Utc>::UNIX_EPOCH),
        point: args.point.as_deref(),
        with_outcomes: args.with_outcomes,
        with_text: args.with_text,
    };
    let exported = crate::llm::decisions::store(&persist)
        .export_decisions(&of)
        .await?;
    match out {
        Some(out) => out.write(&exported.rows)?,
        None => {
            for row in &exported.rows {
                println!("{row}");
            }
        }
    }
    eprintln!("exported {} decision records", exported.rows.len());
    if exported.left_out > 0 {
        eprintln!(
            "{} more were left out, because their text is from a session that is left out or gone, or they do not say whose it is",
            exported.left_out
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsAskArgs {
    pub state: PathBuf,
    pub questions: PathBuf,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

pub(super) async fn overlay(persist: &PersistHandle) -> Result<SettingsOverlay> {
    let rows = persist.fetch_settings().await?;
    Ok(crate::settings::apply_db_rows_to_overlay(rows))
}

async fn ask(args: DecisionsAskArgs, cli: CliOverrides) -> Result<()> {
    let state: serde_json::Value = read_json(&args.state)?;
    let questions: BTreeMap<String, Question> = read_json(&args.questions)?;
    let persist = super::eval::connect(cli, true).await?;
    let overlay = overlay(&persist).await?;
    let decider = Decider::with_mode(&persist, &overlay, "cli_ask", DecisionMode::Cli);
    let asked = decider
        .ask(
            "cli_ask",
            state,
            questions,
            DecisionSubject::default(),
            serde_json::json!({}),
        )
        .await;
    if let Some(error) = &asked.error {
        anyhow::bail!("mike decisions ask: {error}");
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "record_id": asked.record_id,
            "model": decider.model(),
            "answers": asked.answers,
        }))?
    );
    Ok(())
}

pub async fn run(command: DecisionsCommand, cli: CliOverrides) -> Result<()> {
    match command {
        DecisionsCommand::Ask(args) => ask(args, cli).await,
        DecisionsCommand::Loop(args) => decisions_loop(args, cli).await,
        DecisionsCommand::Export(args) => export(args, cli).await,
        DecisionsCommand::ImportReplay(args) => super::decisions_import::run(args, cli).await,
        DecisionsCommand::TrainingSet(args) => training_set(args, cli).await,
        DecisionsCommand::Calls(args) => super::decisions_calls::run(args, cli).await,
        DecisionsCommand::ReaderTexts(args) => super::decisions_reader_texts::run(&args),
        DecisionsCommand::ModelRun(args) => super::decisions_model_run::run(args, cli).await,
        DecisionsCommand::Train => super::decisions_train::run(),
        DecisionsCommand::Replay(args) => super::decisions_replay::run(args, cli).await,
    }
}
