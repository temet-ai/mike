mod correction;
mod directive;
mod jev;
mod kept;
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
mod labelled_db_tests;
#[cfg(test)]
mod lesson_supply_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod stub_tests;
#[cfg(test)]
mod summary_tests;

use std::path::PathBuf;

use anyhow::Result;
use chrono::{DateTime, Utc};
use clap::{Args, ValueEnum};

use self::jev::{Jev, LiveJev};
use self::point::ReplayPoint;
use self::summary::Summary;
use crate::config::CliOverrides;
use crate::store::persistence::PersistHandle;

pub(super) use self::kept::{Output, types_of};
pub(super) use self::point::known_point;
pub(super) use self::run::SCHEMA;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReplayPointArg {
    #[value(name = "turn_judge")]
    TurnJudge,
    #[value(name = "turn_judge_stop")]
    TurnJudgeStop,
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
            Self::TurnJudgeStop => turn_judge::TurnJudgeStop::POINT,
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
    #[arg(
        long,
        help = "The file for the answers, readable by you alone. An existing one is replaced."
    )]
    pub out: PathBuf,
    #[arg(
        long,
        help = "Also write what was asked, with the words of the sessions. Without it each line has a digest of that."
    )]
    pub with_text: bool,
}

async fn finish<P: ReplayPoint>(
    loaded: impl Future<Output = Result<(Vec<P::Item>, usize)>>,
    jev: &impl Jev,
    out: &Output,
) -> Result<Summary> {
    let (items, skipped) = loaded.await?;
    if skipped > 0 {
        eprintln!("{skipped} items had no usable context and were skipped");
    }
    let replayed = run::replay::<P>(&items, jev, out.keeps).await;
    out.write(replayed.outcomes.iter().map(|outcome| &outcome.line))?;
    let summary = summary::summarize(P::POINT, &replayed.outcomes, replayed.stopped);
    summary::print(&summary);
    Ok(summary)
}

async fn execute(
    args: &DecisionsReplayArgs,
    persist: &PersistHandle,
    jev: &impl Jev,
    out: &Output,
) -> Result<Summary> {
    let since = args.since.unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
    let limit = args.limit.unwrap_or(i64::MAX);
    match args.point {
        ReplayPointArg::TurnJudge => {
            let items = turn_judge::load_replies(persist, since, limit);
            finish::<turn_judge::TurnJudge>(items, jev, out).await
        }
        ReplayPointArg::TurnJudgeStop => {
            let items = turn_judge::load_stops(persist, since, limit);
            finish::<turn_judge::TurnJudgeStop>(items, jev, out).await
        }
        ReplayPointArg::Correction => {
            finish::<correction::Correction>(correction::load(persist, since, limit), jev, out)
                .await
        }
        _ => execute_reviewed(args, persist, jev, out).await,
    }
}

async fn execute_reviewed(
    args: &DecisionsReplayArgs,
    persist: &PersistHandle,
    jev: &impl Jev,
    out: &Output,
) -> Result<Summary> {
    let since = args.since.unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
    let limit = args.limit.unwrap_or(i64::MAX);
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
    let out = Output::at(&args.out, args.with_text)?;
    let persist = super::eval::connect(cli, false).await?;
    let jev = LiveJev::connect(&persist, args.point.asked_at()).await?;
    if matches!(args.point, ReplayPointArg::LessonSupply) {
        return lesson_supply::run(&persist, &jev, args.since, &out).await;
    }
    execute(&args, &persist, &jev, &out).await?;
    Ok(())
}
