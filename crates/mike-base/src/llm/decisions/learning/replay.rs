use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::evidence_store::Today;
use super::features::stripped;
use super::hydrate::text_of;
pub use super::hydrate::{Rebuilder, Rebuilding, install_rebuilders};
pub use super::reading::Effective;
use super::reading::THIS_QUESTION;
use super::run_store::Asked;
use crate::llm::decisions::ours::Ours;
use crate::llm::decisions::{DecisionRequest, Question};
use crate::llm::decisions::{by_default, registry};
use crate::settings::SettingsOverlay;
use crate::store::persistence::{PersistError, PersistHandle};

const LONGEST_TURN: Duration = Duration::from_secs(300);
const FAILURES_IN_A_ROW: usize = 3;

#[derive(Debug, Clone, Copy)]
pub struct Composer {
    pub point: &'static str,
    pub axis: &'static str,
    pub version: u32,
    pub effective: Effective,
}

static COMPOSERS: OnceLock<Vec<Composer>> = OnceLock::new();

pub fn install(composers: Vec<Composer>) {
    COMPOSERS.get_or_init(|| composers);
}

pub fn composer(point: &str, axis: &str) -> Option<Composer> {
    COMPOSERS
        .get()?
        .iter()
        .find(|composer| composer.point == point && [axis, "*"].contains(&composer.axis))
        .copied()
}

pub fn todays_answerer(composer: Composer, overlay: &SettingsOverlay) -> String {
    let revision = Ours::at(composer.point, overlay).revision();
    format!("{revision}, applied as v{}", composer.version)
}

pub fn todays(asked: &Asked, overlay: &SettingsOverlay) -> Today {
    if let Some(revision) = by_default::revision(&asked.point, &asked.variant, &asked.axis) {
        let rule = revision
            .split_once('+')
            .map_or(revision.as_str(), |(rule, _)| rule);
        return Today {
            model: rule.to_owned(),
            as_replayed: String::new(),
        };
    }
    let point = registry::get(&asked.point);
    let composer = composer(&asked.point, &asked.axis);
    Today {
        model: point
            .map(|known| Ours::at(known.point, overlay).revision())
            .unwrap_or_default(),
        as_replayed: composer
            .map(|composer| todays_answerer(composer, overlay))
            .unwrap_or_default(),
    }
}

#[derive(Debug, Deserialize)]
struct Ask {
    state: Value,
    questions: BTreeMap<String, Question>,
}

struct Answered {
    answer: Result<String, String>,
    all: Option<Value>,
    latency_ms: Option<i32>,
    is_our_fault: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Replayed {
    pub asked: usize,
    pub left: usize,
    pub without_text: usize,
    pub is_unreachable: bool,
    pub is_elsewhere: bool,
}

async fn waiting(
    persist: &PersistHandle,
    wanted: &[i64],
    model: &str,
) -> Result<Vec<i64>, PersistError> {
    crate::metrics::time_db("learning_replays_waiting", async {
        Ok(sqlx::query_scalar(include_str!("sql/replays_waiting.sql"))
            .bind(wanted)
            .bind(model)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn store(
    persist: &PersistHandle,
    example: i64,
    model: &str,
    answered: &Answered,
) -> Result<(), PersistError> {
    crate::metrics::time_db("learning_store_replay", async {
        sqlx::query(
            "INSERT INTO decisions.learning_replays
                    (example_id, model, answer, error, latency_ms, answers)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (example_id, model) DO NOTHING",
        )
        .bind(example)
        .bind(model)
        .bind(answered.answer.as_ref().ok())
        .bind(answered.answer.as_ref().err())
        .bind(answered.latency_ms)
        .bind(&answered.all)
        .execute(persist.pool())
        .await?;
        Ok(())
    })
    .await
}

fn with_its_question(stored: &Value, ask: &Ask) -> Value {
    let mut stored = stored.clone();
    if let Some(key) = ask.questions.keys().next()
        && ask.questions.len() == 1
        && stored.get(THIS_QUESTION).is_none()
    {
        stored[THIS_QUESTION] = key.as_str().into();
    }
    stored
}

async fn answered(ours: &Ours, composer: Composer, stored: &Value) -> Answered {
    let failed = |why: &str, latency_ms, is_our_fault| Answered {
        answer: Err(why.to_owned()),
        all: None,
        latency_ms,
        is_our_fault,
    };
    let Ok(ask) = serde_json::from_value::<Ask>(stored.clone()) else {
        return failed("the stored question cannot be read", None, true);
    };
    let whole_ask = with_its_question(stored, &ask);
    let request = DecisionRequest {
        model: ours.model().to_owned(),
        state: stripped(ask.state),
        questions: ask.questions,
    };
    let (_, call, result) = ours.answer(&request).await;
    match result {
        Ok(response) => match (composer.effective)(&response.answers, &whole_ask) {
            Some(answer) => Answered {
                answer: Ok(answer),
                all: serde_json::to_value(&response.answers).ok(),
                latency_ms: call.latency_ms,
                is_our_fault: true,
            },
            None => failed("no answer it would act on", call.latency_ms, true),
        },
        Err(_) => failed(
            call.outcome,
            call.latency_ms,
            call.outcome == "schema_error",
        ),
    }
}

pub async fn ask_todays_model(
    persist: &PersistHandle,
    overlay: &SettingsOverlay,
    composer: Composer,
    wanted: &[i64],
    whole_call: bool,
) -> Result<Replayed, PersistError> {
    let ours = Ours::at(composer.point, overlay);
    let answerer = todays_answerer(composer, overlay);
    let waiting = waiting(persist, wanted, &answerer).await?;
    let mut found = Replayed {
        left: waiting.len(),
        ..Replayed::default()
    };
    if !waiting.is_empty() && !ours.is_on_this_machine().await {
        found.is_elsewhere = true;
        return Ok(found);
    }
    let started = std::time::Instant::now();
    let mut failures = 0;
    for example in waiting {
        if started.elapsed() > LONGEST_TURN {
            break;
        }
        let Some(text) = text_of(persist, example, whole_call).await? else {
            found.without_text += 1;
            found.left -= 1;
            continue;
        };
        let answered = answered(&ours, composer, &text).await;
        if !answered.is_our_fault {
            failures += 1;
            if failures == FAILURES_IN_A_ROW {
                found.is_unreachable = true;
                break;
            }
            continue;
        }
        failures = 0;
        store(persist, example, &answerer, &answered).await?;
        found.asked += 1;
        found.left -= 1;
    }
    Ok(found)
}
