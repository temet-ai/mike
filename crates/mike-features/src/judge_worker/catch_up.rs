use chrono::{DateTime, Duration, Utc};

use super::live_judge::LiveJudge;
use crate::eval::rejudge::daily_cap;
use crate::llm::decisions::point::Decider;
use crate::parts::{PartSettings, SettingReader};
use crate::settings::{SettingApplies, SettingsOverlay};
use crate::store::persistence::eval_rejudge::{
    CATCH_UP, NewRejudgeRun, RejudgeRunRow, RejudgeWindow,
};
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const LOOKS_BACK: Duration = Duration::days(45);
const LEFT_TO_THE_LIVE_JUDGE: Duration = Duration::days(1);
const BETWEEN_RUNS: Duration = Duration::days(1);
pub const LOOKED_FOR_EVERY_SECS: i64 = 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatchUpSettings {
    pub on: bool,
}

impl PartSettings for CatchUpSettings {
    const GROUP: &'static str = "Decisions";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            on: from.bool(
                "turn_judge.catch_up",
                true,
                "Judge older turns that have no verdict",
                "Once a day mike looks for turns of the last 45 days that lost their verdict, because their reply turned out to be another message, or never had one, and judges them a few at a time. Only mike's own model is asked, a waiting new turn always goes first, and turn_judge.rejudge_daily_call_cap is the most it judges in a day. mike eval rejudge --cancel ends the run that is going. It works only while the judge worker and the decisions toggle are on.",
            ),
        }
    }
}

pub fn due(runs: &[RejudgeRunRow], now: DateTime<Utc>) -> bool {
    let is_active = runs
        .iter()
        .any(|run| matches!(run.status.as_str(), "queued" | "running"));
    let last = runs
        .iter()
        .filter(|run| run.is_a_catch_up())
        .map(|run| run.created_at)
        .max();
    !is_active && last.is_none_or(|at| at + BETWEEN_RUNS <= now)
}

pub fn had_its_day(run: &RejudgeRunRow, now: DateTime<Utc>) -> bool {
    run.is_a_catch_up() && run.created_at + BETWEEN_RUNS <= now
}

pub fn window(bundle_id: i64, now: DateTime<Utc>) -> RejudgeWindow {
    RejudgeWindow {
        bundle_id,
        since: now - LOOKS_BACK,
        until: now - LEFT_TO_THE_LIVE_JUDGE,
    }
}

pub fn our_model_answers(judge: &LiveJudge<'_>) -> bool {
    judge.jev.as_ref().is_some_and(Decider::applies)
}

pub async fn waiting(persist: &PersistHandle, window: &RejudgeWindow) -> Result<i64, PersistError> {
    persist
        .history_turns_worth_judging(window.bundle_id, window.since, window.until)
        .await
}

pub async fn begin(
    judge: &LiveJudge<'_>,
    overlay: &SettingsOverlay,
    now: DateTime<Utc>,
) -> Result<Option<i64>, PersistError> {
    if !our_model_answers(judge) || !due(&judge.persist.eval().list_rejudge_runs().await?, now) {
        return Ok(None);
    }
    let window = window(judge.bundle.id, now);
    let left = waiting(judge.persist, &window).await?;
    if left == 0 {
        return Ok(None);
    }
    let run = NewRejudgeRun {
        window,
        daily_call_cap: daily_cap(overlay, None),
        estimated_calls: i32::try_from(left).unwrap_or(i32::MAX),
        estimated_usd: Some(0.0),
        created_by: CATCH_UP,
        role: "turn_judge",
    };
    let id = judge.persist.eval().create_rejudge_run(&run).await?;
    tracing::info!(
        run_id = id,
        turns = left,
        "turn judge: catching up on older turns"
    );
    Ok(Some(id))
}

#[cfg(test)]
#[path = "catch_up_tests.rs"]
mod tests;
