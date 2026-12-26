use std::cmp::Reverse;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::detail::group_of;
use super::summary::{label, model_name};
use crate::llm::decisions::view::review::ReviewLine;
use crate::llm::decisions::view::{
    OldLabel, RecordFull, RecordLine, Trace, TraceAnswer, TraceItem, TraceLater, TraceUse,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionRef {
    pub uuid: Uuid,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Judged {
    pub group: &'static str,
    pub verdict: &'static str,
    pub writer: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub mode: String,
    pub question_set: String,
    pub model: String,
    pub outcome: String,
    pub error: Option<String>,
    pub answer: Option<String>,
    pub probability: Option<f64>,
    pub question_count: usize,
    pub applied: Option<String>,
    pub latency_ms: Option<i32>,
    pub machine: Option<String>,
    pub session: Option<SessionRef>,
    pub request_id: Option<i64>,
    pub operator_turn_id: Option<i64>,
    pub evidence: Option<Judged>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordsPage {
    pub records: Vec<Line>,
    pub next_before: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotOffered {
    pub item: String,
    pub question_key: String,
    pub by: String,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    pub method: String,
    pub answer: Option<String>,
    pub probability: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Use {
    pub consumer: String,
    pub action: String,
    pub destination: Option<String>,
    pub status: String,
    pub receipt: Option<String>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub question_key: String,
    pub item: String,
    pub model_answer: Option<String>,
    pub probability: Option<f64>,
    pub used: Option<String>,
    pub method: Option<String>,
    pub changed_because: Option<String>,
    pub compared: Vec<Compared>,
    pub uses: Vec<Use>,
    pub artifact_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Later {
    pub group: &'static str,
    pub question_key: Option<String>,
    pub verdict: Option<&'static str>,
    pub value: Option<String>,
    pub writer: String,
    pub source: String,
    pub at: DateTime<Utc>,
    pub detail: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordDetail {
    #[serde(flatten)]
    pub line: Line,
    pub point: String,
    pub label: &'static str,
    pub served_model: Option<String>,
    pub thresholds: Value,
    pub facts: Value,
    pub text_held: Option<String>,
    pub questions: Value,
    pub answers: Option<Value>,
    pub composed: Option<Value>,
    pub missing: Option<Vec<String>>,
    pub cut: Option<Vec<String>>,
    pub sources: Vec<Value>,
    pub not_offered: Vec<NotOffered>,
    pub items: Vec<Item>,
    pub later: Vec<Later>,
    pub links: Value,
    pub reviews: Vec<ReviewLine>,
}

fn verdict(right: bool) -> &'static str {
    if right { "right" } else { "wrong" }
}

pub fn answer_text(answer: &Value) -> Option<(String, Option<f64>)> {
    if let Some(yes) = answer.get("noul").and_then(Value::as_f64) {
        let share = if yes >= 0.5 { yes } else { 1.0 - yes };
        return Some(((yes >= 0.5).to_string(), Some(share)));
    }
    if let Some(choice) = answer.get("choice").and_then(Value::as_str) {
        let share = answer.get("probabilities").and_then(|p| p.get(choice));
        return Some((choice.to_owned(), share.and_then(Value::as_f64)));
    }
    let score = answer.get("score").and_then(Value::as_f64)?;
    Some((score.to_string(), None))
}

fn answers_of(answers: Option<&Value>) -> Option<&Map<String, Value>> {
    answers.and_then(Value::as_object)
}

pub fn line(row: RecordLine) -> Line {
    let answers = answers_of(row.answers.as_ref());
    let only = answers
        .filter(|a| a.len() == 1)
        .and_then(|a| a.values().next())
        .and_then(answer_text);
    let question_count = answers.map_or(0, Map::len);
    let (answer, probability) = only.map_or((None, None), |(text, share)| (Some(text), share));
    let evidence = match (row.label_right, row.label_writer, row.label_source) {
        (Some(right), Some(writer), Some(source)) => Some(Judged {
            group: if row.proven {
                "proven"
            } else {
                group_of(&writer)
            },
            verdict: verdict(right),
            writer,
            source,
        }),
        _ => None,
    };
    Line {
        id: row.id,
        at: row.at,
        mode: row.mode,
        question_set: row.question_set,
        model: model_name(&row.model).to_owned(),
        outcome: row.outcome,
        error: row.error,
        answer,
        probability,
        question_count,
        applied: row.applied,
        latency_ms: row.latency_ms,
        machine: row.machine,
        session: row.session_uuid.map(|uuid| SessionRef {
            uuid,
            title: row.session_title,
        }),
        request_id: row.request_id,
        operator_turn_id: row.operator_turn_id,
        evidence,
    }
}

pub fn page(rows: Vec<RecordLine>, limit: usize) -> RecordsPage {
    let next_before = (rows.len() == limit)
        .then(|| rows.last().map(|r| r.id))
        .flatten();
    RecordsPage {
        records: rows.into_iter().map(line).collect(),
        next_before,
    }
}

fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn shown_use(used: TraceUse) -> Use {
    Use {
        consumer: used.consumer,
        action: used.action,
        destination: used.destination,
        status: used.status,
        receipt: used.receipt,
        delivered_at: used.delivered_at,
        failure: used.failure,
    }
}

fn traced_item(item: TraceItem, call: &[TraceUse]) -> Item {
    let (decides, rest): (Vec<TraceAnswer>, Vec<TraceAnswer>) =
        item.answers.into_iter().partition(|a| a.decides);
    let decided = decides.into_iter().next();
    let answer = decided.as_ref().and_then(|a| a.answer.clone());
    let uses = if item.uses.is_empty() {
        call.to_vec()
    } else {
        item.uses
    };
    let changed = uses.iter().find(|u| u.overridden_by.is_some());
    let effective = uses.iter().find_map(|u| u.effective.as_ref()).map(plain);
    let used = effective.or_else(|| (!uses.is_empty()).then(|| answer.clone()).flatten());
    Item {
        question_key: item.question_key,
        item: item.item,
        used,
        model_answer: answer,
        probability: decided.as_ref().and_then(|a| a.probability),
        artifact_id: decided.as_ref().and_then(|a| a.artifact_id),
        method: decided.map(|a| a.method),
        changed_because: changed
            .and_then(|u| u.overridden_by.as_deref())
            .map(|why| why.replace('_', " ")),
        compared: rest
            .into_iter()
            .map(|a| Compared {
                method: a.method,
                answer: a.answer,
                probability: a.probability,
            })
            .collect(),
        uses: uses.into_iter().map(shown_use).collect(),
    }
}

fn untraced_items(answers: Option<&Value>) -> Vec<Item> {
    let answers = answers_of(answers).into_iter().flatten();
    answers
        .map(|(key, answer)| {
            let (text, share) = answer_text(answer).map_or((None, None), |(t, s)| (Some(t), s));
            Item {
                question_key: key.clone(),
                item: key.clone(),
                model_answer: text,
                probability: share,
                used: None,
                method: None,
                changed_because: None,
                compared: Vec::new(),
                uses: Vec::new(),
                artifact_id: None,
            }
        })
        .collect()
}

fn from_label(label: OldLabel) -> Later {
    Later {
        group: group_of(&label.writer),
        question_key: None,
        verdict: Some(verdict(label.right)),
        value: None,
        writer: label.writer,
        source: label.source,
        at: label.at,
        detail: label.detail,
    }
}

fn from_trace(key: &str, answered: Option<&str>, seen: TraceLater) -> Later {
    let same = match (answered, seen.value.as_deref()) {
        (Some(a), Some(v)) => Some(a == v),
        _ => None,
    };
    let judged = match (seen.state.as_str(), same) {
        ("settled", Some(same)) => Some(verdict(same)),
        ("excluded", Some(true)) => Some("wrong"),
        _ => None,
    };
    Later {
        group: if seen.proven {
            "proven"
        } else {
            group_of(&seen.writer)
        },
        question_key: Some(key.to_owned()),
        verdict: judged,
        value: seen.value,
        writer: seen.writer,
        source: seen.source,
        at: seen.at,
        detail: seen.detail,
    }
}

fn answered_in(item: &TraceItem) -> Option<&str> {
    let decided = item.answers.iter().find(|a| a.decides)?;
    decided.answer.as_deref()
}

fn best(later: &[Later]) -> Option<Judged> {
    let place = |l: &&Later| match l.group {
        "proven" => 0,
        "partial" => 1,
        "agreement" => 2,
        _ => 3,
    };
    let judged = later.iter().filter(|l| l.verdict.is_some());
    let first = judged.min_by_key(place)?;
    Some(Judged {
        group: first.group,
        verdict: first.verdict?,
        writer: first.writer.clone(),
        source: first.source.clone(),
    })
}

pub fn detail_of(row: RecordFull, trace: Option<Trace>, reviews: Vec<ReviewLine>) -> RecordDetail {
    let traced = trace.is_some();
    let trace = trace.unwrap_or_default();
    let (left_out, asked): (Vec<TraceItem>, Vec<TraceItem>) = trace
        .items
        .into_iter()
        .partition(|i| i.left_out_by.is_some());
    let mut later: Vec<Later> = row.labels.0.into_iter().map(from_label).collect();
    for item in &asked {
        let answered = answered_in(item);
        let seen = item.later.iter().cloned();
        later.extend(seen.map(|s| from_trace(&item.question_key, answered, s)));
    }
    later.sort_by_key(|seen| Reverse(seen.at));
    let items = if asked.is_empty() {
        untraced_items(row.answers.as_ref())
    } else {
        let call = trace.uses_of_the_call;
        asked.into_iter().map(|i| traced_item(i, &call)).collect()
    };
    let mut line = line(RecordLine {
        id: row.id,
        at: row.at,
        mode: row.mode,
        question_set: row.question_set,
        model: row.served_model.clone().unwrap_or(row.model_requested),
        outcome: row.outcome,
        error: row.error,
        applied: row.applied,
        latency_ms: row.latency_ms,
        answers: row.answers.clone(),
        session_uuid: row.session_uuid,
        session_title: row.session_title,
        operator_turn_id: row.operator_turn_id,
        request_id: row.request_id,
        machine: row.machine,
        proven: false,
        label_right: None,
        label_writer: None,
        label_source: None,
    });
    line.evidence = best(&later);
    RecordDetail {
        line,
        label: label(&row.point),
        point: row.point,
        served_model: row.served_model,
        thresholds: row.thresholds,
        facts: row.state,
        text_held: row.text_held,
        questions: row.questions,
        answers: row.answers,
        composed: row.composed,
        missing: traced.then_some(trace.missing),
        cut: traced.then_some(trace.cut),
        sources: trace.sources,
        not_offered: left_out
            .into_iter()
            .map(|i| NotOffered {
                item: i.item,
                question_key: i.question_key,
                by: i.left_out_by.unwrap_or_default().replace('_', " "),
                score: i.score,
            })
            .collect(),
        items,
        later,
        links: json!({
            "message_uuid": row.message_uuid,
            "commit_sha": row.commit_sha,
            "fleet_run_id": row.fleet_run_id,
            "seat": row.seat,
        }),
        reviews,
    }
}

#[cfg(test)]
#[path = "decision_tests.rs"]
mod tests;
