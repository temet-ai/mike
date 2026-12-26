use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers};

use crate::change_record::watch::Decide;
use crate::change_record::watch::author_jev::POINT;
use crate::launch::fleet::decisions::test_support::jev_decider_with;
use crate::llm::decisions::record::DecisionMode;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

#[derive(Clone, Default)]
pub struct Script {
    pub down: Arc<AtomicBool>,
    pub pick: i64,
    pub refuses: Option<&'static str>,
    pub leaves_out: Option<&'static str>,
    pub delay: Duration,
    pub slow: Option<&'static str>,
}

impl Script {
    pub fn picking(session: i64) -> Self {
        Self {
            pick: session,
            ..Self::default()
        }
    }
}

fn file_of(question: &str, state: &Value) -> String {
    let at = question
        .rsplit_once('_')
        .and_then(|(_, number)| number.parse::<usize>().ok())
        .map_or(0, |number| number - 1);
    let one = &state["changed_file"];
    let path = if one.is_null() {
        &state["changed_files"][at]
    } else {
        one
    };
    path.as_str().unwrap_or_default().to_owned()
}

impl Respond for Script {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        if self.down.load(Ordering::Acquire) {
            return ResponseTemplate::new(500);
        }
        let body: Value = request.body_json().unwrap_or_default();
        let picked = format!("s{}", self.pick);
        let mut answers = serde_json::Map::new();
        for question in body["questions"]
            .as_object()
            .into_iter()
            .flat_map(|q| q.keys())
        {
            let file = file_of(question, &body["state"]);
            if self.leaves_out == Some(file.as_str()) {
                continue;
            }
            let answer = if self.refuses == Some(file.as_str()) {
                json!({"type": "refusal"})
            } else if question.starts_with("writes") {
                json!({"type": "noul", "noul": 0.9})
            } else {
                json!({"type": "choice", "choice": picked, "probabilities": {picked.clone(): 0.9}})
            };
            answers.insert(question.clone(), answer);
        }
        let slow = body["questions"]
            .as_object()
            .into_iter()
            .flat_map(|questions| questions.keys())
            .any(|question| self.slow == Some(file_of(question, &body["state"]).as_str()));
        let delay = if slow {
            Duration::from_secs(2)
        } else {
            self.delay
        };
        ResponseTemplate::new(200)
            .set_delay(delay)
            .set_body_json(json!({
                "model": "typesafe/jev-1.14",
                "answers": answers,
                "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
            }))
    }
}

pub struct Model {
    pub server: MockServer,
    pub down: Arc<AtomicBool>,
}

impl Model {
    pub async fn with(script: Script) -> Self {
        let server = MockServer::start().await;
        let down = script.down.clone();
        Mock::given(matchers::method("POST"))
            .respond_with(script)
            .mount(&server)
            .await;
        Self { server, down }
    }

    pub fn goes_down(&self) {
        self.down.store(true, Ordering::Release);
    }

    pub fn answers_again(&self) {
        self.down.store(false, Ordering::Release);
    }

    pub fn decide(&self, persist: &PersistHandle) -> anyhow::Result<Decide> {
        self.decide_within(persist, 30_000)
    }

    pub fn decide_within(&self, persist: &PersistHandle, limit_ms: i64) -> anyhow::Result<Decide> {
        let overlay = SettingsOverlay {
            decisions_timeout_ms: limit_ms,
            ..SettingsOverlay::default()
        };
        let decider = jev_decider_with(&self.server, persist, POINT, DecisionMode::On, &overlay)?;
        Ok(Arc::new(move || Some(decider.clone())))
    }

    pub async fn asked(&self) -> anyhow::Result<Vec<Value>> {
        let all = self.server.received_requests().await.unwrap_or_default();
        Ok(all
            .iter()
            .map(|request| {
                request
                    .body_json::<Value>()
                    .map(|body| body["state"].clone())
            })
            .collect::<Result<_, _>>()?)
    }
}
