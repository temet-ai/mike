use chrono::Utc;
use serde_json::Value;

use super::part::TICK_INTERVAL;
use super::records::Records;
use super::{Idle, Pass, ROLE, Stop, night_pass, quiet_budget, report};
use crate::memory_workers::Skip;
use crate::semantic::KnowledgeState;
use crate::store::persistence::PersistHandle;
use crate::worker_state::Refusal;

const MAX_PASSES: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub enum RunNow {
    Ran(Value),
    NoDatabase,
    TuningOff,
    NotAdmitted(Refusal),
}

struct OperatorAsked;

impl Idle for OperatorAsked {
    async fn is_idle(&self) -> bool {
        true
    }
}

pub async fn run_pass_now(state: &KnowledgeState) -> RunNow {
    let Some(persist) = state.persist().cloned() else {
        return RunNow::NoDatabase;
    };
    if !quiet_budget(state).tuning_enabled {
        records(&persist).await.main.refused(Skip::Off.recorded());
        return RunNow::TuningOff;
    }
    if let Err(refusal) = persist.worker_role_admission(&ROLE, TICK_INTERVAL).await {
        records(&persist).await.main.refused(refusal.clone());
        return RunNow::NotAdmitted(refusal);
    }
    let records = records(&persist).await;
    records.main.started();
    let total = passes(state, &persist).await;
    report(&total);
    records.ran_manually(&total).await;
    let counts = total.counts();
    RunNow::Ran(counts)
}

async fn passes(state: &KnowledgeState, persist: &PersistHandle) -> Pass {
    let budget = quiet_budget(state);
    let mut total = Pass::default();
    for _ in 0..MAX_PASSES {
        let pass = night_pass(state, persist, &budget, Utc::now(), &OperatorAsked).await;
        total.graded += pass.graded;
        total.unanswered = pass.unanswered;
        total.thread_candidates += pass.thread_candidates;
        total.lesson_pairs += pass.lesson_pairs;
        total.tuned = pass.tuned.or(total.tuned);
        total.stopped = pass.stopped;
        if pass.stopped != Some(Stop::MoreToGrade) {
            break;
        }
    }
    total
}

async fn records(persist: &PersistHandle) -> Records {
    Records::open(Some(persist)).await
}
