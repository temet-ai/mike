use std::sync::{Mutex, PoisonError};

use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::config::ProxyConfig;
use crate::extract::signals::RequestSignals;
use crate::pipeline::{RequestStage, StageBody, StageContext};
use crate::quiescence_worker::sweep::SweepContext;
use crate::rerank_nightly::PairsPhase;
use crate::state::lesson_hooks::{
    HookFuture, LessonAttribution, LessonHooks, LessonStage, SupplyCapture,
};
use crate::store::updater::ResponseHook;
use crate::wire::manifest::ManifestBuilder;

type Read = Arc<Mutex<Vec<Option<String>>>>;

struct ReadsModel(Read);

#[async_trait::async_trait]
impl RequestStage for ReadsModel {
    fn name(&self) -> &'static str {
        "lessons"
    }

    fn enabled(&self, _: &StageContext<'_>) -> bool {
        true
    }

    async fn apply(&self, ctx: &StageContext<'_>, _: &mut StageBody) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(client_model::serving(ctx.session_id));
    }
}

struct Lessons(Read);

impl LessonHooks for Lessons {
    fn stage(&self, slot: LessonStage) -> Option<Box<dyn RequestStage>> {
        (slot == LessonStage::SessionLessons)
            .then(|| Box::new(ReadsModel(self.0.clone())) as Box<dyn RequestStage>)
    }

    fn pairs_phase(&self) -> Option<Arc<dyn PairsPhase>> {
        None
    }

    fn response_hook(&self, _: &ProxyConfig, _: Option<bool>) -> Option<Arc<dyn ResponseHook>> {
        None
    }

    fn label_mod_lessons(&self, _: &[u8], _: &mut ManifestBuilder) -> Vec<i64> {
        Vec::new()
    }

    fn spawn_supply_records(&self, _: &AppState, _: SupplyCapture<'_>) {}

    fn attribute(&self, _: &AppState, _: LessonAttribution<'_>) {}

    fn proposer_tick<'a>(&'a self, _: &'a SweepContext<'a>, _: u64, _: bool) -> HookFuture<'a> {
        Box::pin(async {})
    }
}

async fn shape(
    state: &AppState,
    session: &str,
    (model, agent): (&str, Option<&str>),
) -> anyhow::Result<()> {
    let body = json!({
        "model": model,
        "system": [{"type": "text", "text": "You are Claude Code."}],
        "messages": [{"role": "user", "content": "run the narrow check"}],
    });
    let body_bytes = Bytes::from(serde_json::to_vec(&body)?);
    let mut request = axum::http::Request::post("https://api.anthropic.com/v1/messages")
        .header("x-claude-code-session-id", session);
    if let Some(agent) = agent {
        request = request.header("x-claude-code-agent-id", agent);
    }
    let (parts, ()) = request.body(())?.into_parts();
    let signals = RequestSignals::from_parts_and_body(&parts, &body_bytes, state)
        .await
        .map_err(|miss| anyhow::anyhow!("no signals: {miss:?}"))?;
    let accepted = AcceptedRequest {
        parts,
        body_bytes,
        signals,
        session_toggles: state.resolve_session_toggles(session),
        stored_body: None,
    };
    shape_request(state, &accepted, RequestId::next()).await;
    Ok(())
}

#[tokio::test]
async fn stages_of_each_request_read_its_own_model_after_a_switch_and_in_a_subagent()
-> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let read = Read::default();
    state.install_lesson_hooks(Arc::new(Lessons(read.clone())));
    let session = Uuid::new_v4().to_string();

    shape(&state, &session, ("claude-opus-5-5", None)).await?;
    shape(&state, &session, ("claude-opus-5-6", None)).await?;
    assert_eq!(
        client_model::last(&session).as_deref(),
        Some("claude-opus-5-6")
    );
    shape(&state, &session, ("claude-haiku-5-5", Some("agent-1"))).await?;
    assert_eq!(client_model::last(&session), None);

    let read = read.lock().unwrap_or_else(PoisonError::into_inner);
    let read: Vec<Option<&str>> = read.iter().map(Option::as_deref).collect();
    assert_eq!(
        read,
        [
            Some("claude-opus-5-5"),
            Some("claude-opus-5-6"),
            Some("claude-haiku-5-5")
        ]
    );
    assert_eq!(client_model::serving(&session), None);
    Ok(())
}
