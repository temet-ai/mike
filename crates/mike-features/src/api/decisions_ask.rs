use std::collections::BTreeMap;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::base_state::BaseState;
use crate::llm::decisions::learning::replay::{Composer, Effective};
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{self, ByRule, Delivery, ItemEffect, ItemTrace, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::state::AppState;
use crate::store::persistence::{PersistError, PersistHandle};

const MODEL: &str = "model";
const OFF: &str = "off";
const FITTED: &str = "local/learned";
const CONSUMER: &str = "docs_agent_script";
const BY_CHANGED_FILES: &str = "changed_files";
const YES_AT: f64 = 0.5;
const WRITTEN_WITHIN: Duration = Duration::from_secs(5);

const DOCS_AGENT: &str = "docs_agent";

pub const EXTERNAL_POINTS: &[(&str, &str)] = &[(DOCS_AGENT, "docs_agent_v1")];

#[derive(Debug, Deserialize)]
pub struct AskRequest {
    pub point: String,
    pub question_set: String,
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
    #[serde(default)]
    pub settled: BTreeMap<String, bool>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub run: Option<Uuid>,
    #[serde(default)]
    pub cut: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct AskAnswer {
    pub decided_by: &'static str,
    pub answered_by: Option<String>,
    pub record_id: Option<i64>,
    pub answers: Option<Value>,
    pub error: Option<String>,
}

pub fn external_point(point: &str, question_set: &str) -> Option<(&'static str, &'static str)> {
    EXTERNAL_POINTS
        .iter()
        .copied()
        .find(|(p, q)| *p == point && *q == question_set)
}

fn answerer(asked: &Asked, model: &str) -> String {
    let is_fitted = |answer: &&Answer| {
        matches!(
            answer,
            Answer::Noul {
                confidence: Some(_),
                ..
            }
        )
    };
    match asked.answers.values().filter(is_fitted).count() {
        0 => model.to_owned(),
        all if all == asked.answers.len() => FITTED.to_owned(),
        _ => format!("{FITTED} and {model}"),
    }
}

pub fn answer_of(asked: &Asked, applies: bool, model: &str) -> AskAnswer {
    let decided = applies && !asked.failed();
    AskAnswer {
        decided_by: if decided { MODEL } else { OFF },
        answered_by: decided.then(|| answerer(asked, model)),
        record_id: asked.record_id,
        answers: decided
            .then(|| serde_json::to_value(&asked.answers).ok())
            .flatten(),
        error: asked.error.clone(),
    }
}

fn off() -> AskAnswer {
    AskAnswer {
        decided_by: OFF,
        answered_by: None,
        record_id: None,
        answers: None,
        error: None,
    }
}

fn subject_of<'a>(
    commit: Option<&str>,
    questions: impl Iterator<Item = &'a String>,
) -> DecisionSubject {
    let Some(commit) = commit else {
        return DecisionSubject::default();
    };
    let items = questions
        .map(|name| {
            (
                name.clone(),
                ItemTrace::of(format!("commit:{commit}/{name}")),
            )
        })
        .collect();
    DecisionSubject {
        commit_sha: Some(commit.to_owned()),
        trace: Trace {
            items,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn needed(answer: &Answer) -> Option<bool> {
    Some(answer.noul()? >= YES_AT)
}

fn effective(answers: &BTreeMap<String, Answer>, category: &str) -> Option<String> {
    Some(needed(answers.get(category)?)?.to_string())
}

fn composer(axis: &'static str, effective: Effective) -> Composer {
    Composer {
        point: DOCS_AGENT,
        axis,
        version: 1,
        effective,
    }
}

pub fn composers() -> Vec<Composer> {
    vec![
        composer("architecture", |answers, _| {
            effective(answers, "architecture")
        }),
        composer("schema", |answers, _| effective(answers, "schema")),
        composer("guides", |answers, _| effective(answers, "guides")),
        composer("ui_help", |answers, _| effective(answers, "ui_help")),
    ]
}

fn place(run: Uuid, category: &str) -> String {
    format!("docs_run:{run}/{category}")
}

fn effects(
    answers: &BTreeMap<String, Answer>,
    is_used: bool,
    run: Option<Uuid>,
) -> Vec<ItemEffect> {
    answers
        .iter()
        .filter_map(|(name, answer)| {
            let needed = needed(answer)?;
            let action = if needed && is_used { "update" } else { "none" };
            Some(ItemEffect {
                effective: is_used.then(|| json!(needed)),
                destination: run.map(|run| place(run, name)),
                ..ItemEffect::new(name.clone(), CONSUMER, action)
            })
        })
        .collect()
}

async fn record_settled(decider: &Decider, question_set: &'static str, request: &AskRequest) {
    if request.settled.is_empty() {
        return;
    }
    let questions: BTreeMap<String, Question> = request
        .settled
        .keys()
        .map(|name| (name.clone(), noul(name, "needed", "not needed")))
        .collect();
    let answers: BTreeMap<String, Answer> = request
        .settled
        .iter()
        .map(|(name, needed)| {
            let answer = Answer::Noul {
                noul: f64::from(u8::from(*needed)),
                confidence: None,
            };
            (name.clone(), answer)
        })
        .collect();
    let subject = subject_of(request.commit.as_deref(), request.settled.keys());
    let effects = effects(&answers, true, request.run);
    let by = ByRule {
        rule: BY_CHANGED_FILES,
        answers,
    };
    let state = json!({"changed_files": request.state["changed_files"]});
    let asked = decider.settled_by_rule(question_set, &state, &questions, &subject, by);
    let composed = asked.composed(json!({"score": 1.0}));
    decider
        .mark_items(&asked, composed, "chosen", &effects)
        .await;
}

async fn ask(decider: &Decider, question_set: &'static str, request: AskRequest) -> AskAnswer {
    record_settled(decider, question_set, &request).await;
    let run = request.run;
    let mut subject = subject_of(request.commit.as_deref(), request.questions.keys());
    subject.trace.cut = request.cut;
    let asked = decider
        .ask(
            question_set,
            request.state,
            request.questions,
            subject,
            Value::Object(serde_json::Map::new()),
        )
        .await;
    let answer = answer_of(&asked, decider.applies(), decider.model());
    let applied = if answer.decided_by == MODEL {
        "chosen"
    } else {
        "none"
    };
    let effects = effects(&asked.answers, answer.decided_by == MODEL, run);
    let composed = answer.answers.clone().unwrap_or(Value::Null);
    decider
        .mark_items(&asked, composed, applied, &effects)
        .await;
    answer
}

pub async fn post_ask(
    State(state): State<AppState>,
    Json(request): Json<AskRequest>,
) -> Result<Json<AskAnswer>, (StatusCode, Json<Value>)> {
    let Some((point, question_set)) = external_point(&request.point, &request.question_set) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!(
                    "`{}` with question set `{}` is not a decision point callers outside mike may ask",
                    request.point, request.question_set
                ),
                "allowed": EXTERNAL_POINTS,
            })),
        ));
    };
    let Some(decider) = state.decision_env().and_then(|env| env.decider(point)) else {
        return Ok(Json(off()));
    };
    Ok(Json(ask(&decider, question_set, request).await))
}

#[derive(Debug, Deserialize)]
pub struct WentOn {
    pub run: Uuid,
    pub categories: Vec<String>,
}

async fn confirmed(persist: &PersistHandle, report: &WentOn) -> Result<u64, PersistError> {
    trace::settled_within(persist, WRITTEN_WITHIN).await;
    let receipt = format!("docs_run:{}", report.run);
    let arrived: Vec<Delivery> = report
        .categories
        .iter()
        .map(|category| {
            let place = place(report.run, category);
            Delivery::arrived(CONSUMER, place, receipt.clone(), Utc::now())
        })
        .collect();
    trace::confirm(persist, &arrived).await
}

pub async fn post_went_on(
    State(state): State<BaseState>,
    Json(report): Json<WentOn>,
) -> Result<Json<Value>, StatusCode> {
    let Some(persist) = state.persist() else {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    };
    match confirmed(persist, &report).await {
        Ok(confirmed) => Ok(Json(json!({ "confirmed": confirmed }))),
        Err(error) => {
            tracing::warn!(%error, "docs agent: what it went on with could not be kept");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

#[cfg(test)]
#[path = "decisions_ask_fitted_tests.rs"]
mod fitted_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_points_with_their_question_set_may_be_asked() {
        assert_eq!(
            external_point("docs_agent", "docs_agent_v1"),
            Some(("docs_agent", "docs_agent_v1"))
        );
        assert_eq!(external_point("docs_agent", "other_v1"), None);
        assert_eq!(external_point("turn_judge", "docs_agent_v1"), None);
    }

    #[test]
    fn answers_come_back_with_who_gave_them_only_when_the_point_applies() {
        let asked = Asked::answered(BTreeMap::from([(
            "schema".to_owned(),
            Answer::Noul {
                noul: 0.8,
                confidence: None,
            },
        )]));
        let on = answer_of(&asked, true, "local/small-1");
        assert_eq!(on.decided_by, "model");
        assert_eq!(on.answered_by.as_deref(), Some("local/small-1"));
        assert!(on.answers.is_some());
        let shadow = answer_of(&asked, false, "local/small-1");
        assert_eq!(shadow.answered_by, None);
        assert_eq!(shadow.decided_by, "off");
        assert!(shadow.answers.is_none());
        let failed = answer_of(&Asked::failed_with("timeout"), true, "local/small-1");
        assert_eq!(failed.decided_by, "off");
        assert_eq!(failed.error.as_deref(), Some("timeout"));
    }

    fn said(noul: f64, confidence: Option<f64>) -> Answer {
        Answer::Noul { noul, confidence }
    }

    fn both(first: Answer, second: Answer) -> BTreeMap<String, Answer> {
        BTreeMap::from([("guides".to_owned(), first), ("schema".to_owned(), second)])
    }

    #[test]
    fn answered_by_names_the_fitted_model_when_it_answered() {
        let by = |answers| answer_of(&Asked::answered(answers), true, "local/small-1").answered_by;
        let (fitted, asked) = (said(0.9, Some(0.9)), said(0.2, None));
        assert_eq!(
            by(both(fitted.clone(), fitted.clone())).as_deref(),
            Some("local/learned")
        );
        assert_eq!(
            by(both(fitted, asked)).as_deref(),
            Some("local/learned and local/small-1")
        );
    }

    #[test]
    fn effects_name_what_mike_acted_on_only_when_the_script_used_it() {
        let answers = both(said(0.9, None), said(0.2, None));
        let run = Uuid::from_u128(1);
        let used = effects(&answers, true, Some(run));
        assert_eq!(used[0].destination, Some(place(run, "guides")));
        assert_eq!(used[1].destination, Some(place(run, "schema")));
        assert_eq!(used[0].action, "update");
        assert_eq!(used[0].effective, Some(json!(true)));
        assert_eq!(used[1].action, "none");
        assert_eq!(used[1].effective, Some(json!(false)));
        let unused = effects(&answers, false, None);
        assert!(unused.iter().all(|item| item.destination.is_none()));
        assert!(
            unused
                .iter()
                .all(|one| one.action == "none" && one.effective.is_none())
        );
    }

    #[test]
    fn composers_read_each_category_the_way_the_script_does() {
        let answers = both(said(0.5, None), said(0.49, None));
        let read = |axis: &str| {
            let composer = composers().into_iter().find(|one| one.axis == axis)?;
            (composer.effective)(&answers, &Value::Null)
        };
        assert_eq!(read("guides").as_deref(), Some("true"));
        assert_eq!(read("schema").as_deref(), Some("false"));
        assert_eq!(read("ui_help"), None);
    }

    #[test]
    fn each_category_of_a_commit_is_an_item_of_its_own() {
        let names = ["guides".to_owned(), "schema".to_owned()];
        let subject = subject_of(Some("abc1234"), names.iter());
        let keys: Vec<&str> = subject
            .trace
            .items
            .values()
            .map(|item| item.item_key.as_str())
            .collect();
        assert_eq!(keys, ["commit:abc1234/guides", "commit:abc1234/schema"]);
        assert!(subject_of(None, names.iter()).trace.items.is_empty());
    }
}
