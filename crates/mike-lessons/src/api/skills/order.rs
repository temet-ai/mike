use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::state::{Mode, needs_you};
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::proposal_queue::{
    self, Candidate, Decided, Place, Shown, Suggested, Verdict,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::skill_review::SkillFolderRow;
use crate::store::persistence::lessons::skill_review_writes::SkillReview;

const LABEL: &str = "skill draft";
const SOURCE: &str = "operator_skill_review";
pub const KIND: &str = "skill_draft";
const DESCRIPTION_CHARS: usize = 600;

fn key_for(draft_id: i64) -> String {
    format!("{KIND}:{draft_id}")
}

fn question_key(draft_id: i64) -> String {
    format!("skill_draft_{draft_id}")
}

fn item(draft_id: i64, row: &SkillFolderRow) -> Value {
    json!({
        "id": draft_id,
        "skill_folder": row.folder,
        "description": row.description.as_deref().map(|d| head_chars(d, DESCRIPTION_CHARS)),
        "revision": row.revision,
        "lessons_in_draft": row.lesson_count,
        "trigger_score": row.trigger_score,
        "trigger_score_after_patch": row.patched_trigger_score,
        "reviewer": row.reviewer,
        "verdict_reasons": row.verdict_reasons,
        "first_written": row.first_written,
        "live": row.live,
    })
}

fn waiting(rows: &[SkillFolderRow], mode: Mode) -> Vec<(i64, &SkillFolderRow)> {
    rows.iter()
        .filter(|row| needs_you(row, mode))
        .filter_map(|row| Some((row.draft_id?, row)))
        .collect()
}

fn candidate(draft_id: i64, row: &SkillFolderRow) -> Candidate {
    Candidate {
        key: key_for(draft_id),
        question_key: question_key(draft_id),
        label: LABEL,
        item: item(draft_id, row),
    }
}

pub fn spawn_fill(env: Option<DecisionEnv>, rows: &[SkillFolderRow], mode: Mode) {
    let candidates = waiting(rows, mode)
        .into_iter()
        .map(|(id, row)| candidate(id, row))
        .collect();
    proposal_queue::spawn_fill(env, candidates);
}

pub fn cached(env: Option<&DecisionEnv>, rows: &[SkillFolderRow], mode: Mode) -> Suggested {
    let waiting: Vec<Candidate> = waiting(rows, mode)
        .into_iter()
        .map(|(id, row)| candidate(id, row))
        .collect();
    proposal_queue::cached(env, &waiting)
}

pub fn arrange(
    rows: &mut [SkillFolderRow],
    suggested: &BTreeMap<i64, f64>,
    mode: Mode,
    now: DateTime<Utc>,
) -> Vec<Shown> {
    proposal_queue::arrange(rows, suggested, now, |row| Place {
        decided: !needs_you(row, mode) || row.draft_id.is_none(),
        id: row.draft_id.unwrap_or(0),
        since: row.drafted_at,
    })
}

pub async fn record_review(persist: &PersistHandle, draft_id: i64, review: SkillReview) {
    let verdict = match review {
        SkillReview::Approved => Verdict::Accepted,
        SkillReview::Rejected => Verdict::Rejected,
        SkillReview::Cleared => return,
    };
    let decided = Decided {
        kind: KIND,
        id: draft_id,
        question_key: &question_key(draft_id),
        verdict,
        label_source: SOURCE,
    };
    proposal_queue::record_operator_decision(persist, decided).await;
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
