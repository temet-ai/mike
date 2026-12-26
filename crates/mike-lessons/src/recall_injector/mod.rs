use crate::store::persistence::lessons_repo::LessonsPersist as _;
mod answer;
pub mod client_topics;
#[cfg(test)]
mod earlier_tests;
#[cfg(test)]
mod floor_tests;
pub mod formatter;
pub mod parser;
#[cfg(test)]
pub mod push_delivery_tests;
pub mod recall_topics;
pub mod stage;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod thinking_tests;
pub mod topic;
mod topic_background;
mod topic_cache;
pub mod topic_line;
mod unknown_topic;

pub use answer::{NearMissLearning, RecallAnswer, Recalled, answer_recall, recall};
pub use unknown_topic::Untold;

use bytes::Bytes;
use serde_json::Value;

use crate::conversation::ContinuedReply;
use crate::injection::Refusal;
use crate::lesson_cache::LessonSnapshot;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::Decider;
use crate::proxy::remote_control::inject::{PushDeps, try_push_reminder};
use crate::reminders::inject::{InjectBookkeeping, inject_system_reminder};
use crate::reminders::supply_floor::rows::keep_rows;
use crate::reminders::supply_floor::{self, Candidate, Context};
use crate::steerer::stage::recap::is_recap_or_compaction_call;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::store::persistence::PersistHandle;

pub use crate::store::persistence::lessons::LessonRow;
pub use parser::scan_recall_tags;
use unknown_topic::{has_rows, without_rows};

pub use crate::lessons_settings::RecallInjectorConfig;

#[derive(Debug)]
pub enum RecallOutcome {
    Declined(&'static str),
    Injected {
        new_body: Bytes,
        topics: Vec<String>,
        unknown: Vec<String>,
        lesson_count: usize,
    },
}

pub struct RecallInjectionRequest<'a> {
    pub raw: &'a [u8],
    pub project_id: Option<i64>,
    pub persist: &'a Option<PersistHandle>,
    pub snapshot: &'a LessonSnapshot,
    pub cfg: &'a RecallInjectorConfig,
    pub request_id: RequestId,
    pub session_id: &'a str,
    pub push_deps: &'a PushDeps,
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn apply_recall_injection(req: RecallInjectionRequest<'_>) -> RecallOutcome {
    apply_recall_injection_with(req, None, &crate::conversation::NO_REPLY).await
}

pub async fn apply_recall_injection_with(
    req: RecallInjectionRequest<'_>,
    decisions: Option<&DecisionEnv>,
    reply: &ContinuedReply,
) -> RecallOutcome {
    let RecallInjectionRequest {
        raw,
        project_id,
        persist,
        snapshot,
        cfg,
        request_id,
        session_id,
        push_deps,
    } = req;
    if !cfg.enabled {
        return RecallOutcome::Declined("recall_disabled");
    }

    let Ok(value) = serde_json::from_slice::<Value>(raw) else {
        return RecallOutcome::Declined("recall_body_not_json");
    };

    let assistant_text = collect_assistant_text(&value, reply);
    let topics = scan_recall_tags(&assistant_text);
    if topics.is_empty() {
        return RecallOutcome::Declined("recall_no_tags");
    }

    let Some(persist) = persist.as_ref() else {
        return RecallOutcome::Declined("recall_no_persist");
    };
    let Some(project_id) = project_id else {
        return RecallOutcome::Declined("recall_no_project");
    };

    let asking = i64::try_from(request_id.as_u64()).ok();
    let near = decisions.map(|env| (env, session_id, assistant_text.as_str(), asking));
    let Some(Gathered {
        rows: found,
        topics,
        unknown,
    }) = gather_lessons_for_topics(persist, project_id, &topics, cfg, near).await
    else {
        return RecallOutcome::Declined("recall_no_lessons");
    };
    let nothing_to_give = if found.is_empty() {
        "recall_no_lessons"
    } else {
        "recall_lessons_below_floor"
    };
    let floor = SupplyFloor {
        decisions,
        session_id,
        request_id,
        text: &assistant_text,
    };
    let rows = floor.keep(found).await;
    let untold = if unknown.is_empty() || is_recap_or_compaction_call(raw) {
        Untold::default()
    } else {
        Untold::of(snapshot, Some(project_id), session_id, &unknown)
    };
    if rows.is_empty() && untold.is_empty() {
        return RecallOutcome::Declined(nothing_to_give);
    }
    let target = RecallTarget {
        session_id,
        raw,
        request_id,
    };
    deliver(target, push_deps, topics, rows, untold).await
}

async fn deliver(
    target: RecallTarget<'_>,
    push_deps: &PushDeps,
    topics: Vec<String>,
    mut rows: Vec<LessonRow>,
    untold: Untold,
) -> RecallOutcome {
    let session_id = target.session_id;
    let mut lessons = formatter::format_recall_reminder(&topics, &rows);
    let held = lessons
        .as_deref()
        .is_some_and(|text| crate::held_blocks::holds_text(session_id, text) == Some(true));
    if held && !untold.is_empty() {
        rows.clear();
        lessons = None;
    }
    let Some(payload) = untold.before(lessons) else {
        return RecallOutcome::Declined("recall_nothing_to_format");
    };
    let probe = SystemReminder {
        source: ReminderSource::Recall,
        payload,
    };
    let admission = push_deps.gate.admit(session_id, &probe);
    if admission.suppression_reason().is_some() {
        return RecallOutcome::Declined("recall_gate_suppressed_already_held");
    }
    if admission.may_wake()
        && let Ok(recipient) = session_id.parse::<uuid::Uuid>()
        && try_push_reminder(push_deps, recipient, &probe).await
    {
        untold.told(session_id);
        return RecallOutcome::Declined("recall_delivered_out_of_band");
    }
    inject_recall_reminder(target, &probe, topics, rows, untold)
}

struct RecallTarget<'a> {
    session_id: &'a str,
    raw: &'a [u8],
    request_id: RequestId,
}

struct SupplyFloor<'a> {
    decisions: Option<&'a DecisionEnv>,
    session_id: &'a str,
    request_id: RequestId,
    text: &'a str,
}

fn row_candidate(row: &LessonRow) -> Candidate<'_> {
    Candidate {
        id: row.id,
        kind: &row.kind,
        text: &row.text,
        situational: false,
        topic_line: false,
    }
}

impl SupplyFloor<'_> {
    async fn keep(&self, rows: Vec<LessonRow>) -> Vec<LessonRow> {
        let decider = self
            .decisions
            .and_then(|env| env.decider(supply_floor::POINT))
            .map(Decider::inline);
        let context = Context::for_request(self.session_id, self.request_id, self.text);
        keep_rows(decider.as_ref(), &context, rows, row_candidate).await
    }
}

struct Gathered {
    rows: Vec<LessonRow>,
    topics: Vec<String>,
    unknown: Vec<String>,
}

async fn list_rows(
    persist: &PersistHandle,
    project_id: i64,
    topics: &[String],
    per_topic_limit: i64,
) -> Option<Vec<LessonRow>> {
    match persist
        .lessons()
        .list_recall_lessons(project_id, topics, per_topic_limit)
        .await
    {
        Ok(rows) => Some(rows),
        Err(e) => {
            tracing::warn!(
                error = %e,
                project_id,
                "recall_injector: list_recall_lessons failed — skipping injection"
            );
            None
        }
    }
}

async fn gather_lessons_for_topics(
    persist: &PersistHandle,
    project_id: i64,
    topics: &[String],
    cfg: &RecallInjectorConfig,
    near: Option<(&DecisionEnv, &str, &str, Option<i64>)>,
) -> Option<Gathered> {
    let per_topic_limit = i64::try_from(cfg.max_lessons_per_topic).unwrap_or(i64::MAX);
    let mut rows = list_rows(persist, project_id, topics, per_topic_limit).await?;
    let mut requested = topics.to_vec();
    let mut missing = without_rows(topics, &rows);
    if let Some((env, session, context, request)) = near {
        let mappings = topic_background::lookup(
            env,
            persist,
            project_id,
            &missing,
            topic_background::Request {
                session,
                text: context,
                request_id: request,
            },
        );
        let mapped = mappings
            .iter()
            .map(|m| m.mapped.clone())
            .filter(|m| !requested.contains(m))
            .collect::<Vec<_>>();
        if !mapped.is_empty() {
            rows.extend(list_rows(persist, project_id, &mapped, per_topic_limit).await?);
            requested.extend(mapped);
        }
        missing.retain(|typed| {
            !mappings
                .iter()
                .any(|m| m.typed == *typed && has_rows(&m.mapped, &rows))
        });
    }
    Some(Gathered {
        rows: order_by_requested_topics(&requested, rows),
        topics: requested,
        unknown: missing,
    })
}

fn order_by_requested_topics(topics: &[String], rows: Vec<LessonRow>) -> Vec<LessonRow> {
    let mut by_topic: std::collections::HashMap<String, Vec<LessonRow>> =
        std::collections::HashMap::new();
    for row in rows {
        if let Some(topic) = row.topic.clone() {
            by_topic.entry(topic).or_default().push(row);
        }
    }
    topics
        .iter()
        .filter_map(|topic| by_topic.remove(topic))
        .flatten()
        .collect()
}

fn inject_recall_reminder(
    target: RecallTarget<'_>,
    reminder: &SystemReminder,
    topics: Vec<String>,
    all_rows: Vec<LessonRow>,
    untold: Untold,
) -> RecallOutcome {
    let mut post = Bytes::from(target.raw.to_vec());
    let mut stored: Option<Bytes> = None;
    let mut applied = false;
    let injected = inject_system_reminder(
        target.session_id,
        reminder,
        &mut InjectBookkeeping {
            post_filter_body: &mut post,
            filtered_stored: &mut stored,
            filter_applied: &mut applied,
            request_id: target.request_id,
        },
    );
    match injected {
        Ok(()) => {}
        Err(Refusal::Suppressed(_)) => {
            return RecallOutcome::Declined("recall_gate_suppressed_already_held");
        }
        Err(Refusal::NoUserTurn) => return RecallOutcome::Declined("recall_inject_failed"),
        Err(Refusal::Unspliceable) => return RecallOutcome::Declined("recall_unspliceable"),
    }

    let lesson_count = all_rows.len();
    let topics = topics
        .into_iter()
        .filter(|topic| {
            all_rows
                .iter()
                .any(|row| row.topic.as_deref() == Some(topic))
        })
        .collect();

    RecallOutcome::Injected {
        new_body: post,
        topics,
        unknown: untold.told(target.session_id),
        lesson_count,
    }
}

fn collect_assistant_text(value: &Value, reply: &ContinuedReply) -> String {
    let messages = value
        .get("messages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut out = String::new();
    if let Some(message) = reply.latest_assistant(messages) {
        push_assistant_text(message, &mut out);
    }
    out
}

fn push_assistant_text(msg: &Value, out: &mut String) {
    if msg.get("role").and_then(Value::as_str) != Some("assistant") {
        return;
    }
    match msg.get("content") {
        Some(Value::String(s)) => push_line(out, s),
        Some(Value::Array(blocks)) => {
            for block in blocks {
                if let Some("text") = block.get("type").and_then(Value::as_str)
                    && let Some(text) = block.get("text").and_then(Value::as_str)
                {
                    push_line(out, text);
                }
            }
        }
        _ => {}
    }
}

fn push_line(out: &mut String, text: &str) {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(text);
}
