mod correction;
mod directive;
mod jev;
mod labelled;
mod leaf_judge;
mod lesson_supply;
mod lesson_supply_counts;
mod phrase;
mod point;
mod run;
mod session;
mod summary;
mod turn_judge;
mod turn_review;

#[cfg(test)]
mod lesson_supply_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod stub_tests;
#[cfg(test)]
mod summary_tests;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use clap::{Args, ValueEnum};

use self::jev::{Jev, LiveJev};
use self::point::ReplayPoint;
use self::run::Replayed;
use self::summary::Summary;
use crate::config::CliOverrides;
use crate::store::persistence::PersistHandle;

pub(super) use self::point::known_point;
pub(super) use self::run::SCHEMA;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReplayPointArg {
    #[value(name = "turn_judge")]
    TurnJudge,
    #[value(name = "correction")]
    Correction,
    #[value(name = "directive")]
    Directive,
    #[value(name = "turn_judge_review")]
    TurnJudgeReview,
    #[value(name = "leaf_judge")]
    LeafJudge,
    #[value(name = "diagnostic_phrase")]
    DiagnosticPhrase,
    #[value(name = "session_judge")]
    SessionJudge,
    #[value(name = "lesson_supply")]
    LessonSupply,
}

impl ReplayPointArg {
    fn asked_at(self) -> &'static str {
        match self {
            Self::TurnJudge => turn_judge::TurnJudge::POINT,
            Self::Correction => correction::Correction::POINT,
            Self::Directive => directive::Directive::POINT,
            Self::TurnJudgeReview => turn_review::TurnReview::POINT,
            Self::LeafJudge => leaf_judge::LeafJudge::POINT,
            Self::DiagnosticPhrase => phrase::Phrase::POINT,
            Self::SessionJudge => session::Session::POINT,
            Self::LessonSupply => crate::reminders::supply_floor::questions::POINT,
        }
    }
}

#[derive(Debug, Clone, Args)]
pub struct DecisionsReplayArgs {
    #[arg(long, value_enum)]
    pub point: ReplayPointArg,
    #[arg(long)]
    pub limit: Option<i64>,
    #[arg(long)]
    pub since: Option<DateTime<Utc>>,
    #[arg(long)]
    pub out: PathBuf,
}

fn write_lines(path: &Path, replayed: &Replayed) -> Result<()> {
    let mut file =
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    for outcome in &replayed.outcomes {
        writeln!(file, "{}", outcome.line)?;
    }
    Ok(())
}

async fn finish<P: ReplayPoint>(
    loaded: impl Future<Output = Result<(Vec<P::Item>, usize)>>,
    jev: &impl Jev,
    out: &Path,
) -> Result<Summary> {
    let (items, skipped) = loaded.await?;
    if skipped > 0 {
        eprintln!("{skipped} items had no usable context and were skipped");
    }
    let replayed = run::replay::<P>(&items, jev).await;
    write_lines(out, &replayed)?;
    let summary = summary::summarize(P::POINT, &replayed.outcomes, replayed.stopped);
    summary::print(&summary);
    Ok(summary)
}

async fn execute(
    args: &DecisionsReplayArgs,
    persist: &PersistHandle,
    jev: &impl Jev,
) -> Result<Summary> {
    let since = args.since.unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
    let limit = args.limit.unwrap_or(i64::MAX);
    let out = args.out.as_path();
    match args.point {
        ReplayPointArg::TurnJudge => {
            finish::<turn_judge::TurnJudge>(turn_judge::load(persist, since, limit), jev, out).await
        }
        ReplayPointArg::Correction => {
            finish::<correction::Correction>(correction::load(persist, since, limit), jev, out)
                .await
        }
        _ => execute_reviewed(args, persist, jev).await,
    }
}

async fn execute_reviewed(
    args: &DecisionsReplayArgs,
    persist: &PersistHandle,
    jev: &impl Jev,
) -> Result<Summary> {
    let since = args.since.unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
    let limit = args.limit.unwrap_or(i64::MAX);
    let out = args.out.as_path();
    match args.point {
        ReplayPointArg::Directive => {
            finish::<directive::Directive>(directive::load(persist, since, limit), jev, out).await
        }
        ReplayPointArg::TurnJudgeReview => {
            finish::<turn_review::TurnReview>(turn_review::load(persist, since, limit), jev, out)
                .await
        }
        ReplayPointArg::LeafJudge => {
            finish::<leaf_judge::LeafJudge>(leaf_judge::load(persist, since, limit), jev, out).await
        }
        ReplayPointArg::DiagnosticPhrase => {
            finish::<phrase::Phrase>(phrase::load(persist, since, limit), jev, out).await
        }
        ReplayPointArg::SessionJudge => {
            finish::<session::Session>(session::load(persist, since, limit), jev, out).await
        }
        _ => Err(anyhow::anyhow!("not a hand-labelled replay point")),
    }
}

pub(super) async fn run(args: DecisionsReplayArgs, cli: CliOverrides) -> Result<()> {
    let persist = super::eval::connect(cli, false).await?;
    let jev = LiveJev::connect(&persist, args.point.asked_at()).await?;
    if matches!(args.point, ReplayPointArg::LessonSupply) {
        return lesson_supply::run(&persist, &jev, args.since, &args.out).await;
    }
    execute(&args, &persist, &jev).await?;
    Ok(())
}
