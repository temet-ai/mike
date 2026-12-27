mod compare;
pub mod draft;
mod evidence;
mod older;
mod place;
mod private_text;
mod refusal;
mod room;
mod wording;

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;

use self::draft::Draft;
use self::evidence::Evidence;
use self::refusal::Refusal;
use self::room::Room;
use super::{ProposerDeps, worker_lock};
use crate::learning_audit::discovery::{self, Discovery, Signal};
use crate::llm::LlmError;
use crate::store::persistence::PersistError;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::lessons::proposals::ProposalError;
use crate::store::persistence::lessons::proposals::worked_examples::{SavedExample, WorkedFind};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const LOOKBACK_DAYS: i64 = 3;
const SEARCH_EVERY: Duration = Duration::from_secs(3_600);

static LAST_SEARCH: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct TechniqueReport {
    pub found: usize,
    pub older_found: usize,
    pub drafted: u64,
    pub older_drafted: u64,
    pub created: u64,
    pub backed: u64,
    pub turned_down: u64,
    pub corroborated: u64,
    pub budget_exhausted: bool,
    pub errors: u64,
}

impl TechniqueReport {
    fn failed(&mut self, error: impl std::fmt::Display, doing: &'static str) {
        tracing::warn!(%error, doing, "lesson_proposer: a worked example could not be handled");
        self.errors += 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Continue,
    Stop,
}

pub async fn run_pass(deps: &ProposerDeps<'_>) -> TechniqueReport {
    let mut report = TechniqueReport::default();
    if !deps.embedding.is_available() {
        return report;
    }
    let Some(lock) = lock(deps, &mut report).await else {
        return report;
    };
    let now = Utc::now();
    let mut room = None;
    if place::waiting(deps, &mut report).await == Next::Continue && search_is_due(Instant::now()) {
        room = learn_from_recent(deps, &mut report, now).await;
    }
    promote_corroborated(deps, &mut report).await;
    worker_lock::give_up(lock).await;
    if let Some(room) = room {
        older::learn(deps, &mut report, room, now).await;
    }
    report
}

async fn lock(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
) -> Option<sqlx::Transaction<'static, sqlx::Postgres>> {
    worker_lock::take(deps.persist).await.unwrap_or_else(|_| {
        report.errors += 1;
        None
    })
}

fn due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.duration_since(last) >= SEARCH_EVERY)
}

fn search_is_due(now: Instant) -> bool {
    let mut last = LAST_SEARCH.lock().unwrap_or_else(PoisonError::into_inner);
    let is_due = due(*last, now);
    if is_due {
        *last = Some(now);
    }
    is_due
}

fn signal_code(signal: Signal) -> &'static str {
    match signal {
        Signal::RecoveredCheck => "recovered_check",
        Signal::OtherRoute => "other_route",
        Signal::CleanSuccess => "clean_success",
    }
}

fn worked_find(found: Discovery) -> WorkedFind {
    WorkedFind {
        project_id: found.project_id,
        session_id: found.session_id,
        turn_id: found.turn_id,
        request_id: found.request_id,
        signal: signal_code(found.signal).to_owned(),
        kind: found.kind,
        request_ids: found.request_ids,
    }
}

async fn learn_from_recent(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    now: DateTime<Utc>,
) -> Option<Room> {
    let since = now - TimeDelta::days(LOOKBACK_DAYS);
    let found = match discovery::discover(deps.persist, since, now).await {
        Ok(found) => found,
        Err(error) => {
            report.failed(error, "searching for verified work");
            return None;
        }
    };
    report.found += found.len();
    let finds = found.into_iter().map(worked_find).collect();
    let mut room = Room::for_recent();
    match read(deps, report, finds, &mut room).await {
        Next::Continue => room.left_for_older(),
        Next::Stop => None,
    }
}

async fn read(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    finds: Vec<WorkedFind>,
    room: &mut Room,
) -> Next {
    let unread = match deps.persist.lessons().unread_worked_finds(finds).await {
        Ok(unread) => unread,
        Err(error) => {
            report.failed(error, "leaving out finds that were read before");
            return Next::Stop;
        }
    };
    for find in room.pick(unread) {
        if read_one(deps, report, find, room.share_of_daily_calls).await == Next::Stop {
            return Next::Stop;
        }
    }
    Next::Continue
}

async fn reserve(deps: &ProposerDeps<'_>, share: i64) -> Result<bool, PersistError> {
    if deps.llm.budget().calls_now == 0 {
        return Ok(false);
    }
    let daily_limit = deps
        .settings
        .quiet
        .effective_limit(deps.persist, deps.settings.max_per_day)
        .await;
    super::reserve_call(deps.persist, daily_limit / share).await
}

async fn gather(deps: &ProposerDeps<'_>, find: &WorkedFind) -> Result<Evidence, PersistError> {
    let lessons = deps.persist.lessons();
    let steps = lessons.worked_steps(find).await?;
    let asked = lessons.worked_prompt(find.turn_id).await?;
    let ended = deps.persist.dossier().turn_answers(&[find.turn_id]).await?;
    Ok(Evidence::new(
        asked.as_deref(),
        ended.get(&find.turn_id).map(String::as_str),
        &steps,
    ))
}

async fn read_one(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    find: WorkedFind,
    share: i64,
) -> Next {
    let evidence = match gather(deps, &find).await {
        Ok(evidence) => evidence,
        Err(error) => {
            report.failed(error, "reading the tool calls behind a find");
            return Next::Stop;
        }
    };
    let mut saved = SavedExample {
        find,
        draft: Draft::default(),
        model: deps.llm.model().to_owned(),
        cost_usd: None,
        generation_id: None,
    };
    if evidence.steps.is_empty() {
        return turn_down(deps, report, &saved, &Refusal::NoStepsLeft).await;
    }
    match reserve(deps, share).await {
        Ok(true) => {}
        Ok(false) => {
            report.budget_exhausted = true;
            return Next::Stop;
        }
        Err(error) => {
            report.failed(error, "reserving a call");
            return Next::Stop;
        }
    }
    match draft::call(deps.llm, &evidence, deps.settings.max_chars).await {
        Ok((draft, usage)) => {
            saved.cost_usd = usage.cost_usd;
            saved.generation_id = usage.generation_id;
            match draft.verified(&evidence.steps, deps.settings.max_chars) {
                Ok(draft) => keep(deps, report, SavedExample { draft, ..saved }).await,
                Err(refusal) => turn_down(deps, report, &saved, &refusal).await,
            }
        }
        Err(LlmError::Schema(_)) => turn_down(deps, report, &saved, &Refusal::NoUsableAnswer).await,
        Err(error) if error.is_refusal() => {
            report.budget_exhausted = true;
            Next::Stop
        }
        Err(error) => {
            report.failed(error, "drafting an example");
            Next::Stop
        }
    }
}

async fn keep(deps: &ProposerDeps<'_>, report: &mut TechniqueReport, saved: SavedExample) -> Next {
    if let Err(error) = deps.persist.lessons().save_worked_draft(&saved).await {
        report.failed(error, "saving a draft");
        return Next::Stop;
    }
    report.drafted += 1;
    place::draft(deps, report, saved).await
}

async fn turn_down(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    saved: &SavedExample,
    refusal: &Refusal,
) -> Next {
    match deps
        .persist
        .lessons()
        .turn_down_worked_find(saved, &refusal.to_string())
        .await
    {
        Ok(()) => {
            report.turned_down += 1;
            Next::Continue
        }
        Err(error) => {
            report.failed(error, "turning a find down");
            Next::Stop
        }
    }
}

async fn promote_corroborated(deps: &ProposerDeps<'_>, report: &mut TechniqueReport) {
    let lessons = deps.persist.lessons();
    let min_evidence = deps.settings.auto_promote_min_evidence;
    let ready = match lessons.corroborated_examples(min_evidence).await {
        Ok(ready) => ready,
        Err(error) => return report.failed(error, "finding corroborated examples"),
    };
    for lesson_id in ready {
        match lessons
            .approve_lesson_candidate(lesson_id, None, "corroboration")
            .await
        {
            Ok(()) => report.corroborated += 1,
            Err(ProposalError::NotPending | ProposalError::NotFound) => {}
            Err(ProposalError::Persist(error)) => {
                report.failed(error, "making a corroborated example daily");
            }
        }
    }
}

#[cfg(test)]
mod pass_tests;
#[cfg(test)]
mod schedule_tests;
