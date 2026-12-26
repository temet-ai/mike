use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::status_rules;
use crate::base_state::BaseState;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::tail_chars;
use crate::llm::decisions::trace::{ItemEffect, LEARNING, Trace, passed_over};
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::work_threads::{
    EntryInput, HistoryPage, ThreadDetail, ThreadIdentity, ThreadState,
};

pub const POINT: &str = "thread_status";
pub const QUESTION_SET: &str = "thread_status_v1";
pub const SUGGEST_AT: f64 = 0.8;
pub const FINISHED: &str = "finished";
pub const PARKED: &str = "parked";
pub const DONE: &str = "done";
pub const CONSUMER: &str = "thread_finding";
pub const PARKED_STATUS: &str = "parked";
const OPEN_STATUSES: [&str; 3] = ["active", "implementing", "review"];
const WAITS_ON_A_STEP: &str = "a step outside the thread was asked for in the last two days";
const FIELD_CHARS: usize = 1200;
const RECENT_ENTRIES: i64 = 5;
const HOLD_HOURS: i64 = 48;
const WAIT_WORDS: [&str; 7] = [
    "waiting",
    "waits",
    "awaiting",
    "pending",
    "blocked",
    "requested",
    "until",
];
const OUTSIDE_STEP_PREFIXES: [&str; 3] = ["deploy", "review", "merge"];
const OUTSIDE_STEP_WORDS: [&str; 4] = ["check", "checks", "ci", "pr"];

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub status: &'static str,
    pub probability: f64,
}

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([
        (
            FINISHED.to_owned(),
            noul(
                "A work thread records the latest state of some work. Does the latest state show the work finished?",
                "Everything the goal asked for is done, and there are no next steps, blockers or open questions left.",
                "Work remains: there are next steps, blockers, open questions or the goal is not yet met.",
            ),
        ),
        (
            PARKED.to_owned(),
            noul(
                "A work thread records the latest state of some work. Does the latest state show the work parked?",
                "The work stopped on purpose and waits on something outside this thread, such as another thread, a decision or a later date.",
                "The work is being carried on, or is finished, or stopped for no stated reason.",
            ),
        ),
    ])
}

pub fn questions_about(facts: &Value) -> BTreeMap<String, Question> {
    let mut questions = questions();
    if status_rules::held_back(PARKED_STATUS, facts).is_some() {
        questions.remove(PARKED);
    }
    questions
}

pub fn with_numbers(facts: &Value, questions: &BTreeMap<String, Question>) -> Value {
    let numbers = status_rules::numbers(facts);
    let of_each = questions.keys().map(|key| (key.clone(), numbers.clone()));
    let mut asked_about = facts.clone();
    asked_about[LEARNING] = Value::Object(of_each.collect());
    asked_about
}

fn hours_since_checkpoint(latest: &ThreadState, now: DateTime<Utc>) -> i64 {
    (now - latest.updated_at).num_hours().max(0)
}

fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn names_a_wait(words: &[String]) -> bool {
    words.iter().any(|word| WAIT_WORDS.contains(&word.as_str()))
}

fn names_an_outside_step(words: &[String]) -> bool {
    words.iter().any(|word| {
        OUTSIDE_STEP_PREFIXES
            .iter()
            .any(|prefix| word.starts_with(prefix))
            || OUTSIDE_STEP_WORDS.contains(&word.as_str())
    })
}

fn newest_entry_text(detail: &ThreadDetail) -> String {
    detail
        .history
        .iter()
        .filter(|entry| entry.kind != "finding")
        .max_by_key(|entry| entry.ord)
        .map(|entry| format!("{} {}", entry.summary, entry.body))
        .unwrap_or_default()
}

pub fn waits_on_outside_step(detail: &ThreadDetail, now: DateTime<Utc>) -> bool {
    let Some(latest) = detail.state.as_ref() else {
        return false;
    };
    if hours_since_checkpoint(latest, now) >= HOLD_HOURS {
        return false;
    }
    let text = format!("{} {}", latest.next_up, newest_entry_text(detail));
    let words = words_of(&text);
    names_a_wait(&words) && names_an_outside_step(&words)
}

pub fn facts(thread: &ThreadIdentity, latest: &ThreadState, now: DateTime<Utc>) -> Value {
    json!({
        "slug": thread.slug,
        "title": thread.title,
        "goal": thread.goal.as_deref().map(|g| tail_chars(g, FIELD_CHARS)),
        "current_status": thread.status,
        "hours_since_last_checkpoint": hours_since_checkpoint(latest, now),
        "tldr": tail_chars(&latest.tldr, FIELD_CHARS),
        "where_we_are": tail_chars(&latest.where_we_are, FIELD_CHARS),
        "next_up": tail_chars(&latest.next_up, FIELD_CHARS),
        "blockers": tail_chars(&latest.blockers, FIELD_CHARS),
        "open_questions": tail_chars(&latest.open_questions, FIELD_CHARS),
    })
}

pub fn item_key(thread: i64, latest: &ThreadState) -> String {
    format!(
        "thread:{thread}/state:{}",
        latest.updated_at.timestamp_micros()
    )
}

pub fn group_key(thread: i64) -> String {
    format!("thread:{thread}")
}

pub fn compose(asked: &Asked) -> Option<Suggestion> {
    if asked.failed() {
        return None;
    }
    let finished = asked.noul(FINISHED)?;
    let parked = asked.noul(PARKED).unwrap_or(0.0);
    let (status, probability) = if finished >= parked {
        (DONE, finished)
    } else {
        (PARKED_STATUS, parked)
    };
    (probability >= SUGGEST_AT).then_some(Suggestion {
        status,
        probability,
    })
}

fn is_open(detail: &ThreadDetail) -> bool {
    detail
        .thread
        .status
        .as_deref()
        .is_none_or(|status| OPEN_STATUSES.contains(&status))
}

fn already_suggested(detail: &ThreadDetail) -> bool {
    let Some(latest) = detail.state.as_ref() else {
        return false;
    };
    detail.history.iter().any(|entry| {
        entry.kind == "finding"
            && entry.created_at >= latest.updated_at
            && entry
                .data
                .as_ref()
                .and_then(|data| data.get("point"))
                .and_then(Value::as_str)
                == Some(POINT)
    })
}

fn body_of(detail: &ThreadDetail, suggestion: &Suggestion) -> String {
    let current = detail.thread.status.as_deref().unwrap_or("not set");
    let looks = if suggestion.status == DONE {
        "finished"
    } else {
        "parked"
    };
    format!(
        "The decision model suggests this thread looks {looks} ({:.0}% sure) from its latest state. The status is still `{current}`; mike does not change it. If the suggestion is right, set the status to `{}` with a checkpoint or a patch.",
        suggestion.probability * 100.0,
        suggestion.status
    )
}

async fn write_finding(
    persist: &PersistHandle,
    project: i64,
    detail: &ThreadDetail,
    suggestion: &Suggestion,
) -> Option<i32> {
    let data = json!({
        "point": POINT,
        "suggested_status": suggestion.status,
        "probability": suggestion.probability,
        "current_status": detail.thread.status,
    });
    let summary = format!("The decision model suggests status `{}`", suggestion.status);
    let input = EntryInput {
        slug: &detail.thread.slug,
        kind: "finding",
        body: &body_of(detail, suggestion),
        summary: Some(&summary),
        session_uuid: None,
        commit_sha: None,
        data: Some(&data),
    };
    match persist
        .launch()
        .add_work_thread_entry(project, &input)
        .await
    {
        Ok(written) => Some(written.entry.ord),
        Err(error) => {
            tracing::warn!(%error, slug = %detail.thread.slug, "thread_status: could not write the suggestion");
            None
        }
    }
}

pub async fn run(decider: &Decider, persist: &PersistHandle, project: i64, slug: &str) {
    let page = HistoryPage {
        limit: RECENT_ENTRIES,
        before_ord: None,
    };
    let Ok(detail) = persist.launch().get_work_thread(project, slug, page).await else {
        return;
    };
    let now = Utc::now();
    let Some(latest) = detail.state.as_ref() else {
        return;
    };
    if !is_open(&detail) {
        return passed_over(persist, POINT, "closed", 1);
    }
    if already_suggested(&detail) {
        return passed_over(persist, POINT, "already_suggested", 1);
    }
    let shown = facts(&detail.thread, latest, now);
    let questions = questions_about(&shown);
    let asked = decider
        .ask(
            QUESTION_SET,
            with_numbers(&shown, &questions),
            questions.clone(),
            subject_of(project, &detail.thread, latest),
            json!({"suggest_at": SUGGEST_AT}),
        )
        .await;
    let found = compose(&asked);
    let held = found
        .as_ref()
        .and_then(|found| held_back_by(found, &detail, &shown, now));
    let suggestion = found.filter(|_| decider.applies() && held.is_none());
    let written = match &suggestion {
        Some(found) => write_finding(persist, project, &detail, found).await,
        None => None,
    };
    let score = suggestion.as_ref().map_or(1.0, |found| found.probability);
    let verdict = json!({
        "score": score,
        "slug": detail.thread.slug,
        "suggested_status": suggestion.as_ref().map(|found| found.status),
        "held_back": held,
    });
    let applied = if written.is_some() {
        "suggested"
    } else {
        "none"
    };
    let effects = effects_of(
        &questions,
        suggestion.as_ref(),
        held,
        (detail.thread.id, written),
    );
    decider
        .mark_items(&asked, asked.composed(verdict), applied, &effects)
        .await;
}

fn effective(answers: &BTreeMap<String, Answer>, ask: &Value, status: &str) -> Option<String> {
    let asked = Asked::answered(answers.clone());
    if questions_about(&ask["state"])
        .keys()
        .any(|key| asked.noul(key).is_none())
    {
        return None;
    }
    let suggested = compose(&asked)
        .filter(|found| status_rules::held_back(found.status, &ask["state"]).is_none())
        .is_some_and(|found| found.status == status);
    Some(suggested.to_string())
}

pub fn effective_finished(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    effective(answers, ask, DONE)
}

pub fn effective_parked(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    effective(answers, ask, PARKED_STATUS)
}

fn held_back_by(
    found: &Suggestion,
    detail: &ThreadDetail,
    facts: &Value,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    status_rules::held_back(found.status, facts)
        .or_else(|| waits_on_outside_step(detail, now).then_some(WAITS_ON_A_STEP))
}

fn shortened(thread: &ThreadIdentity, latest: &ThreadState) -> Vec<String> {
    [
        ("goal", thread.goal.as_deref().unwrap_or_default()),
        ("tldr", &latest.tldr),
        ("where_we_are", &latest.where_we_are),
        ("next_up", &latest.next_up),
        ("blockers", &latest.blockers),
        ("open_questions", &latest.open_questions),
    ]
    .into_iter()
    .filter(|(_, text)| text.chars().nth(FIELD_CHARS).is_some())
    .map(|(field, _)| format!("{field} before its last {FIELD_CHARS} characters"))
    .collect()
}

fn subject_of(project: i64, thread: &ThreadIdentity, latest: &ThreadState) -> DecisionSubject {
    DecisionSubject {
        project_id: Some(project),
        trace: Trace {
            subject_key: Some(item_key(thread.id, latest)),
            group_key: Some(group_key(thread.id)),
            cut: shortened(thread, latest),
            known_until: Some(latest.updated_at),
            feature_version: Some(status_rules::VERSION.to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn effects_of(
    asked_about: &BTreeMap<String, Question>,
    suggestion: Option<&Suggestion>,
    held: Option<&'static str>,
    (thread, written): (i64, Option<i32>),
) -> Vec<ItemEffect> {
    [(FINISHED, DONE), (PARKED, PARKED_STATUS)]
        .into_iter()
        .filter(|(question, _)| asked_about.contains_key(*question))
        .map(|(question, status)| {
            let suggested = suggestion.is_some_and(|found| found.status == status);
            let action = if suggested { "suggest" } else { "none" };
            ItemEffect {
                effective: Some(json!(suggested)),
                overridden_by: held.map(str::to_owned),
                destination: written
                    .filter(|_| suggested)
                    .map(|ord| format!("thread:{thread}/entry:{ord}")),
                ..ItemEffect::new(question, CONSUMER, action)
            }
        })
        .collect()
}

pub fn spawn(state: &BaseState, project: i64, slug: String) {
    let Some(decider) = state.decision_env().and_then(|env| env.decider(POINT)) else {
        return;
    };
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    state.tracker.spawn(async move {
        run(&decider, &persist, project, &slug).await;
    });
}

#[cfg(test)]
#[path = "status_suggest_tests.rs"]
mod tests;
