use bytes::Bytes;

use crate::extract::signals::RequestSignals;
use crate::feature_toggles::ResolvedToggles;
use crate::pipeline;
use crate::state::AppState;
use crate::steerer;
use crate::store::models::{RequestId, SystemReminder};
use crate::wire::manifest::{ManifestBuilder, sha256_hex};

pub struct MutationStageParams<'a> {
    pub state: &'a AppState,
    pub body_bytes: &'a Bytes,
    pub session_toggles: &'a ResolvedToggles,
    pub signals: &'a RequestSignals,
    pub request_id: RequestId,
}

pub struct MutationOutcome {
    pub post_filter_body: Bytes,
    pub filter_applied: bool,
    pub firing_rule_ids: Vec<i64>,
    pub injected_lesson_ids: Vec<i64>,
    pub injected_topics: Vec<String>,
    pub manifest: ManifestBuilder,
    pub injected_reminders: Vec<SystemReminder>,
    pub held: Option<pipeline::held::Pending>,
}

fn exempt_outcome(body_bytes: &Bytes) -> MutationOutcome {
    MutationOutcome {
        post_filter_body: body_bytes.clone(),
        filter_applied: false,
        firing_rule_ids: Vec::new(),
        injected_lesson_ids: Vec::new(),
        injected_topics: Vec::new(),
        manifest: ManifestBuilder::new(sha256_hex(body_bytes.as_ref())),
        injected_reminders: Vec::new(),
        held: None,
    }
}

async fn stage_body(state: &AppState, body_bytes: &Bytes) -> pipeline::StageBody {
    let reply = state.store.read().await.continued_reply(body_bytes);
    pipeline::StageBody::new(body_bytes.clone(), sha256_hex(body_bytes.as_ref())).with_reply(reply)
}

pub async fn run_mutation_stages(params: MutationStageParams<'_>) -> MutationOutcome {
    let MutationStageParams {
        state,
        body_bytes,
        session_toggles,
        signals,
        request_id,
    } = params;

    if signals.mutation_exempt {
        return exempt_outcome(body_bytes);
    }

    let session_id = signals.session_id.as_str();
    let turn_origin = &signals.turn_origin;

    let filter_cfg = state.filter_config.load_full();
    let lesson_snapshot = state.lesson_cache.load();
    let lane = crate::injected_replay::lane_key(signals);
    let (mut body, _primed) = tokio::join!(
        stage_body(state, body_bytes),
        crate::state_store::prime_session(session_id, crate::state_store::REQUEST_PRIME_BUDGET),
    );
    body.stamp_state(super::state_stamp::current(state, session_id));
    crate::injected_replay::replay_into(&state.injected_replay, &lane, &mut body);
    let after_replay = body.body().clone();
    let stage_ctx = pipeline::StageContext {
        state,
        session_toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lesson_snapshot,
        session_id,
        cwd: &signals.cwd,
        project_id: signals.project_id(),
        turn_origin,
        request_id,
        is_tool_loop: signals.is_tool_loop,
        subagent_persona: signals.subagent_persona.as_deref(),
        has_agent_id: signals.claude_code_agent_id.is_some(),
    };
    pipeline::held::begin(&stage_ctx, &after_replay).await;
    pipeline::run(
        &pipeline::stages_before_steerer(state.lesson_hooks()),
        &stage_ctx,
        &mut body,
    )
    .await;

    let pipeline::StageBodyParts {
        original,
        body: mut post_filter_body,
        mut filtered_stored,
        mut filter_applied,
        firing_rule_ids,
        injected_lesson_ids,
        injected_topics,
        mut manifest,
        reply,
    } = body.into_parts();

    let injected_reminders = {
        let mut bk = crate::reminders::inject::InjectBookkeeping {
            post_filter_body: &mut post_filter_body,
            filtered_stored: &mut filtered_stored,
            filter_applied: &mut filter_applied,
            request_id,
        };
        steerer::stage::drain(state, session_id, turn_origin, &mut bk, &mut manifest).await
    };
    if post_filter_body != after_replay {
        record_injected_replay(state, &lane, &original, &post_filter_body);
    }

    let mut body = pipeline::StageBody::from_parts(pipeline::StageBodyParts {
        original,
        body: post_filter_body,
        filtered_stored,
        filter_applied,
        firing_rule_ids,
        injected_lesson_ids,
        injected_topics,
        manifest,
        reply,
    });
    pipeline::run(&pipeline::stages_after_steerer(), &stage_ctx, &mut body).await;
    let held = pipeline::held::observe(&stage_ctx, &mut body);
    let pipeline::StageBodyParts {
        body: post_filter_body,
        filter_applied,
        firing_rule_ids,
        injected_lesson_ids,
        injected_topics,
        manifest,
        ..
    } = body.into_parts();

    MutationOutcome {
        post_filter_body,
        filter_applied,
        firing_rule_ids,
        injected_lesson_ids,
        injected_topics,
        manifest,
        injected_reminders,
        held,
    }
}

fn record_injected_replay(state: &AppState, lane: &str, original: &[u8], sent: &[u8]) {
    if let Some(captured) = state.injected_replay.capture(lane, original, sent) {
        crate::injected_replay::store::persist(state, lane, &captured);
    }
}
