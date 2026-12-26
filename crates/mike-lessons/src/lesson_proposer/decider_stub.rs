use std::sync::Arc;

use serde_json::{Map, Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::{ProposerDeps, ProposerSettings};
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::semantic::SemanticConfig;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

const UNREACHABLE: &str = "http://127.0.0.1:1";
const MODEL: &str = "typesafe/jev-1.14";

pub(crate) struct StubDecider {
    server: MockServer,
}

pub(crate) fn noul(p: f64) -> Value {
    json!({ "type": "noul", "noul": p })
}

pub(crate) fn pick(option: &str) -> Value {
    json!({ "type": "choice", "choice": option, "probabilities": { option: 0.9 } })
}

pub(crate) fn refusal() -> Value {
    json!({ "type": "refusal" })
}

pub(crate) const LEFT_OUT: Value = Value::Null;

fn reply(request: &Request, answer: impl Fn(&str, &Value) -> Value) -> ResponseTemplate {
    let asked = body_of(request);
    let answers: Map<String, Value> = asked["questions"]
        .as_object()
        .into_iter()
        .flat_map(Map::keys)
        .map(|key| (key.clone(), answer(key, &asked["state"])))
        .filter(|(_, answer)| *answer != LEFT_OUT)
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "model": MODEL,
        "answers": answers,
        "usage": { "input_tokens": 10, "output_tokens": 1, "cost": 0.0 },
    }))
}

fn body_of(request: &Request) -> Value {
    serde_json::from_slice(&request.body).unwrap_or(Value::Null)
}

impl StubDecider {
    pub(crate) async fn refusing_more_than_one_question(
        answer: impl Fn(&str, &Value) -> Value + Send + Sync + 'static,
    ) -> Self {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/alpha/decisions"))
            .respond_with(move |request: &Request| {
                let asked = body_of(request);
                if asked["questions"].as_object().map_or(0, Map::len) > 1 {
                    ResponseTemplate::new(413)
                } else {
                    reply(request, &answer)
                }
            })
            .mount(&server)
            .await;
        Self { server }
    }

    pub(crate) async fn failing() -> Self {
        Self::failing_with(500).await
    }

    pub(crate) async fn failing_with(status: u16) -> Self {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/alpha/decisions"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        Self { server }
    }

    pub(crate) async fn answering(
        answer: impl Fn(&str, &Value) -> Value + Send + Sync + 'static,
    ) -> Self {
        let stub = Self {
            server: MockServer::start().await,
        };
        stub.now_answers(answer).await;
        stub
    }

    pub(crate) async fn now_answers(
        &self,
        answer: impl Fn(&str, &Value) -> Value + Send + Sync + 'static,
    ) {
        self.server.reset().await;
        Mock::given(method("POST"))
            .and(path("/alpha/decisions"))
            .respond_with(move |request: &Request| reply(request, &answer))
            .mount(&self.server)
            .await;
    }

    pub(crate) async fn calls(&self) -> usize {
        self.server
            .received_requests()
            .await
            .map_or(0, |requests| requests.len())
    }

    pub(crate) fn env(&self, persist: &PersistHandle) -> anyhow::Result<DecisionEnv> {
        self.env_in_mode(persist, "on")
    }

    pub(crate) fn env_in_mode(
        &self,
        persist: &PersistHandle,
        mode: &str,
    ) -> anyhow::Result<DecisionEnv> {
        self.env_with(persist, |_| mode)
    }

    pub(crate) fn env_of_one_point(
        &self,
        persist: &PersistHandle,
        point: &str,
    ) -> anyhow::Result<DecisionEnv> {
        self.env_with(persist, |other| if other == point { "on" } else { "off" })
    }

    fn env_with<'m>(
        &self,
        persist: &PersistHandle,
        mode: impl Fn(&str) -> &'m str,
    ) -> anyhow::Result<DecisionEnv> {
        let client = OpenRouterClient::new(
            "sk-test".to_owned(),
            MODEL.to_owned(),
            Some(self.server.uri()),
            None,
        )?;
        let mut overlay = SettingsOverlay::default();
        for point in crate::settings::meta_decisions::POINTS {
            overlay
                .decisions_point_modes
                .insert(point.point.to_owned(), mode(point.point).to_owned());
        }
        Ok(DecisionEnv::new(
            client,
            persist.clone(),
            true,
            Arc::new(overlay),
        ))
    }
}

pub(crate) const EMBEDDER: &str = "test-embedder";

pub(crate) async fn embedder(vector: Vec<f32>) -> (MockServer, EmbeddingService) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "embedding": vector }] })),
        )
        .mount(&server)
        .await;
    let service = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: server.uri(),
        model: EMBEDDER.to_owned(),
        ..EmbeddingConfig::default()
    });
    (server, service)
}

pub(crate) struct Bench {
    pub(crate) env: DecisionEnv,
    pub(crate) embedding: EmbeddingService,
    pub(crate) settings: ProposerSettings,
    pub(crate) llm: OpenRouterClient,
    semantic: SemanticConfig,
}

impl Bench {
    pub(crate) fn new(env: DecisionEnv) -> anyhow::Result<Self> {
        let llm = OpenRouterClient::new(
            "sk-test".to_owned(),
            "test-model".to_owned(),
            Some(UNREACHABLE.to_owned()),
            None,
        )?
        .with_role(LlmRole::LessonProposer);
        Ok(Self {
            env,
            embedding: EmbeddingService::new(&EmbeddingConfig {
                enabled: false,
                url: UNREACHABLE.to_owned(),
                ..EmbeddingConfig::default()
            }),
            settings: ProposerSettings::default(),
            llm,
            semantic: SemanticConfig::default(),
        })
    }

    pub(crate) fn deps(&self) -> ProposerDeps<'_> {
        ProposerDeps {
            persist: self.env.persist(),
            llm: &self.llm,
            embedding: &self.embedding,
            semantic: &self.semantic,
            settings: &self.settings,
            decisions: Some(&self.env),
        }
    }
}

pub(crate) async fn let_the_wait_after_unusable_answers_pass(
    persist: &PersistHandle,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE decisions.records SET created_at = created_at - interval '1 day'")
        .execute(persist.pool())
        .await?;
    Ok(())
}
