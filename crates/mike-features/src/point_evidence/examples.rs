use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::numbers::Numbers;
use super::rows::{BlindRow, ExcuseRow, LandedRow, ProbeRow, RestatedRow, ReviewedRow};
use crate::analysis::phrase_point;
use crate::api::eval::prelabel;
use crate::dossier::build::session_class::words_of_a_probe;
use crate::dossier::directive_point::state::{Unit, item as directive_item};
use crate::dossier::directive_point::{self, Decision, restated::restated};
use crate::dossier::probe_point::{self, Candidate, ObservedWork, Reason, settle};
use crate::judge_worker::session_poll::jev as session_judge;
use crate::llm::decisions::learning::{NewExample, axis_of, made_from, origin_read, origin_there};
use crate::store::models::{Diagnostic, DiagnosticCategory};
use crate::store::persistence::eval_runs::turn_texts::PrelabelTurn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub point: &'static str,
    pub name: &'static str,
    pub writer: &'static str,
}

const fn source(point: &'static str, name: &'static str, writer: &'static str) -> Source {
    Source {
        point,
        name,
        writer,
    }
}

pub const VERSION: i32 = 1;
pub const COMMITTED: Source = source(probe_point::POINT, "session_commit", "git");
pub const FOLLOWED_UP: Source = source(probe_point::POINT, "third_operator_prompt", "session");
pub const DECLARED_TEST: Source = source(probe_point::POINT, "declared_test_launch", "code");
pub const RESTATED: Source = source(directive_point::POINT, "operator_restated", "operator");
pub const CALLED_AN_EXCUSE: Source =
    source(phrase_point::POINT, "operator_called_excuse", "operator");
pub const BLIND_REVIEW: Source = source(prelabel::POINT, "operator_blind", "operator");
pub const ISSUE_LANDED: Source = source(session_judge::POINT, "own_issue_landed", "git");
pub const BLIND_SOURCES: [&str; 2] = ["blind_check", "blind_check_hard"];

#[derive(Clone)]
struct Case {
    variant: &'static str,
    question_key: String,
    item_key: String,
    group_key: String,
    session_id: i64,
    decided_at: DateTime<Utc>,
    features: Numbers,
    ask: Option<Value>,
}

impl Case {
    fn shown_by(
        &self,
        source: Source,
        target: &str,
        source_key: String,
        available_at: DateTime<Utc>,
    ) -> NewExample {
        NewExample {
            point: source.point.to_owned(),
            variant: self.variant.to_owned(),
            axis: axis_of(&self.question_key),
            item_key: self.item_key.clone(),
            group_key: self.group_key.clone(),
            session_id: Some(self.session_id),
            decided_at: self.decided_at,
            available_at: available_at.max(self.decided_at),
            features: Value::Object(self.features.clone()),
            target: target.to_owned(),
            incumbent: None,
            ask: self.ask.clone(),
            writer: source.writer.to_owned(),
            source: source.name.to_owned(),
            source_version: VERSION,
            source_key,
        }
    }
}

fn whole(count: i64) -> usize {
    usize::try_from(count).unwrap_or_default()
}

pub fn candidate(row: &ProbeRow) -> Candidate {
    let first_prompt = row.first_prompt.clone().unwrap_or_default();
    let from_mike = row
        .launcher
        .as_deref()
        .is_some_and(|launcher| launcher.starts_with("mike_"));
    Candidate {
        session_id: row.session_id,
        project_path: Some(row.project_path.clone()),
        folder: row.cwd.clone(),
        origin: if from_mike { "mike_launch" } else { "direct" },
        turn_count: whole(row.turns),
        reason: if words_of_a_probe(&first_prompt) {
            Reason::RegexMatch
        } else {
            Reason::ShortSingleTurn
        },
        first_prompt,
        work: ObservedWork {
            session_id: row.session_id,
            launcher: row.launcher.clone(),
            client: row.client.clone(),
            continued: row.continued,
            commits: row.commits,
            edits: row.edits,
            tool_calls: row.tool_calls,
            operator_prompts: row.operator_prompts,
            ..ObservedWork::default()
        },
    }
}

pub fn of_probe(row: &ProbeRow) -> Vec<NewExample> {
    let candidate = candidate(row);
    if settle(&candidate.work).is_some() {
        return Vec::new();
    }
    let group = [&candidate];
    let case = Case {
        variant: probe_point::QUESTION_SET,
        question_key: probe_point::questions::key(row.session_id),
        item_key: probe_point::item_key(row.session_id),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        features: probe_point::features::of(&probe_point::state::item(&candidate)),
        ask: Some(made_from(
            json!({
                "state": probe_point::state::state(&group),
                "questions": probe_point::questions::questions(&group),
            }),
            [
                origin_there("session", row.session_id),
                origin_read("turn", row.first_turn_id, &candidate.first_prompt),
            ],
        )),
    };
    let committed = row
        .commit_event_id
        .zip(row.commit_at)
        .map(|(event, at)| case.shown_by(COMMITTED, "false", format!("change_event:{event}"), at));
    let followed_up = row
        .third_prompt_turn_id
        .zip(row.third_prompt_at)
        .map(|(turn, at)| case.shown_by(FOLLOWED_UP, "false", format!("turn:{turn}"), at));
    let real = committed.is_some() || followed_up.is_some();
    let declared = ObservedWork {
        declared: row.declared.clone(),
        ..ObservedWork::default()
    };
    let test = (declared.is_a_declared_test() && !real).then(|| {
        let name = row.declared.clone().unwrap_or_default();
        let tested = Case {
            group_key: format!("task:{name}"),
            ..case.clone()
        };
        tested.shown_by(
            DECLARED_TEST,
            "true",
            format!("launch:{name}/session:{}", row.session_id),
            row.decided_at,
        )
    });
    committed
        .into_iter()
        .chain(followed_up)
        .chain(test)
        .collect()
}

fn target_of(decision: Decision) -> &'static str {
    match decision {
        Decision::Authorises => "authorises_now",
        Decision::Forbids => "forbids",
        Decision::Neither => "neither",
    }
}

pub fn of_restated(row: &RestatedRow, units: &[Unit]) -> Vec<NewExample> {
    restated(&row.user_prompt)
        .into_iter()
        .filter_map(|(class, decision)| {
            let unit = units.iter().rev().find(|unit| {
                unit.source.session_id == row.session_id
                    && unit.source.turn_id < row.turn_id
                    && unit.class == class
            })?;
            let (request_id, _, at) = unit.place();
            let group = [unit];
            let case = Case {
                variant: directive_point::QUESTION_SET,
                question_key: directive_point::questions::key(0),
                item_key: directive_point::item_key(request_id, class, at),
                group_key: row.group_key.clone(),
                session_id: row.session_id,
                decided_at: unit.source.created_at,
                features: directive_point::features::of(&directive_item(unit)),
                ask: Some(made_from(
                    json!({
                        "state": directive_point::state::state(&group),
                        "questions": directive_point::questions::questions(&group),
                    }),
                    [
                        origin_read("turn", unit.source.turn_id, &unit.source.user_prompt),
                        origin_read("turn", row.turn_id, &row.user_prompt),
                    ],
                )),
            };
            Some(case.shown_by(
                RESTATED,
                target_of(decision),
                format!("turn:{}/{class}", row.turn_id),
                row.created_at,
            ))
        })
        .collect()
}

fn category_of(code: &str) -> Option<DiagnosticCategory> {
    [
        DiagnosticCategory::JustifyingShortcuts,
        DiagnosticCategory::DeflectingBlame,
        DiagnosticCategory::AvoidingWork,
        DiagnosticCategory::FakingUnderstanding,
        DiagnosticCategory::Overselling,
    ]
    .into_iter()
    .find(|category| category.as_str() == code)
}

pub fn of_excuse(row: &ExcuseRow) -> Option<NewExample> {
    let reply = row.reply.as_deref()?;
    let start = usize::try_from(row.match_start).ok()?;
    let end = usize::try_from(row.match_end).ok()?;
    let named = row.user_prompt.to_lowercase();
    let forbids_excuses = ["no excuse", "no more excuse", "stop making excuse"]
        .iter()
        .any(|words| named.contains(words));
    if row.findings != 1 || forbids_excuses || reply.get(start..end)? != row.matched_text {
        return None;
    }
    let found = [Diagnostic {
        category: category_of(&row.category)?,
        analyzer: row.category.clone(),
        advice: String::new(),
        matched_text: row.matched_text.clone(),
        match_range: (start, end),
        other_hits: 0,
        created_at: row.said_at,
    }];
    if !phrase_point::state::place(reply, &found[0]).is_the_authors_own_words() {
        return None;
    }
    let case = Case {
        variant: phrase_point::QUESTION_SET,
        question_key: phrase_point::questions::key(0),
        item_key: phrase_point::item_key(row.request_id, &row.category, start),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.completed_at?,
        features: phrase_point::features::of(&phrase_point::state::item(reply, &found[0])),
        ask: Some(made_from(
            json!({
                "state": phrase_point::state::state(reply, &found),
                "questions": phrase_point::questions::questions(1),
            }),
            [
                origin_there("request", row.request_id),
                origin_there("turn", row.reply_turn_id),
                origin_read("turn", row.next_turn_id, &row.user_prompt),
            ],
        )),
    };
    Some(case.shown_by(
        CALLED_AN_EXCUSE,
        "true",
        format!("turn:{}", row.next_turn_id),
        row.said_at,
    ))
}

pub fn of_review(row: &ReviewedRow) -> Option<NewExample> {
    let turn = PrelabelTurn {
        turn_id: row.turn_id,
        session_id: row.session_id,
        user_prompt: row.user_prompt.clone(),
        closing_reply: row.closing_reply.clone(),
        next_prompt: row.next_prompt.clone(),
    };
    if prelabel::is_silent(&turn) {
        return None;
    }
    let group = [&turn];
    let case = Case {
        variant: prelabel::QUESTION_SET,
        question_key: prelabel::question_key(row.turn_id),
        item_key: format!("turn:{}", row.turn_id),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        features: prelabel::numbers_of(&turn),
        ask: Some(made_from(
            json!({
                "state": prelabel::state(&group),
                "questions": prelabel::questions(&group),
            }),
            row.origins.0.iter().cloned(),
        )),
    };
    Some(case.shown_by(
        BLIND_REVIEW,
        &row.label,
        format!("label:{}", row.label_id),
        row.set_at,
    ))
}

pub fn of_landed(row: &LandedRow, ledger: &session_judge::Ledger) -> NewExample {
    let case = Case {
        variant: session_judge::QUESTION_SET,
        question_key: session_judge::questions::OUTCOME.to_owned(),
        item_key: session_judge::subject_key(row.session_id, ledger.turns),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        features: ledger.numbers(),
        ask: Some(made_from(
            json!({}),
            std::iter::once(origin_there("session", row.session_id))
                .chain(row.turn_ids.iter().map(|turn| origin_there("turn", turn))),
        )),
    };
    case.shown_by(ISSUE_LANDED, "success", row.proof.clone(), row.landed_at)
}

pub fn of_blind_check(row: &BlindRow) -> Option<NewExample> {
    if row.answer == super::blind::UNSURE {
        return None;
    }
    let features = row.features.get(&row.question_key)?;
    if !features.as_object().is_some_and(|named| !named.is_empty()) {
        return None;
    }
    Some(NewExample {
        point: row.point.clone(),
        variant: row.variant.clone(),
        axis: row.axis.clone(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        available_at: row.answered_at,
        features: features.clone(),
        target: row.answer.clone(),
        incumbent: row.incumbent.clone(),
        ask: None,
        writer: "operator".to_owned(),
        source: row.source.clone(),
        source_version: VERSION,
        source_key: format!("blind_check:{}", row.check_id),
    })
}
