use bytes::Bytes;

use super::carried::CarriedReminders;
use crate::extract::signals::RequestSignals;
use crate::feature_toggles::ResolvedToggles;
use crate::injected_replay::attempts::AwaitedAnswer;
use crate::injected_replay::{RecordKey, RequestReplay};
use crate::pipeline;
use crate::state::AppState;
use crate::steerer;
use crate::store::models::RequestId;
use crate::wire::manifest::{ManifestBuilder, sha256_hex};

pub struct MutationStageParams<'a> {
    pub state: &'a AppState,
    pub body_bytes: &'a Bytes,
    pub session_toggles: &'a ResolvedToggles,
    pub signals: &'a RequestSignals,
    pub request_id: RequestId,
}

pub struct MutationOutcome {
    pub place: Option<crate::store::persistence::session_tree::RequestPlace>,
    pub post_filter_body: Bytes,
    pub filter_applied: bool,
    pub awaited_answer: Option<AwaitedAnswer>,
    pub firing_rule_ids: Vec<i64>,
    pub injected: pipeline::Injected,
    pub manifest: ManifestBuilder,
    pub injected_reminders: CarriedReminders,
    pub held: Option<pipeline::held::Pending>,
}

fn exempt_outcome(body_bytes: &Bytes) -> MutationOutcome {
    MutationOutcome {
        place: None,
        post_filter_body: body_bytes.clone(),
        filter_applied: false,
        awaited_answer: None,
        firing_rule_ids: Vec::new(),
        injected: pipeline::Injected::default(),
        manifest: ManifestBuilder::new(sha256_hex(body_bytes.as_ref())),
        injected_reminders: CarriedReminders::default(),
        held: None,
    }
}

async fn stage_body(state: &AppState, body_bytes: &Bytes) -> pipeline::StageBody {
    let reply = state.store.read().await.continued_reply(body_bytes);
    pipeline::StageBody::new(body_bytes.clone(), sha256_hex(body_bytes.as_ref())).with_reply(reply)
}

fn replay_lane(state: &AppState, signals: &RequestSignals, project: Option<i64>) -> String {
    let lane = crate::injected_replay::lane_key(signals);
    if state.persist().is_none() {
        return lane;
    }
    match project {
        Some(id) => format!("{lane}:project:{id}"),
        None => format!("{lane}:global"),
    }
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
    let (mut body, (_, place)) = tokio::join!(
        stage_body(state, body_bytes),
        crate::extract::signals::prime_request(state, session_id),
    );
    let project_id = place.map(|place| place.project_id);
    let lane = replay_lane(state, signals, project_id);
    body.stamp_state(super::state_stamp::current(state, session_id));
    let replay = crate::injected_replay::replay_into(&state.injected_replay, &lane, &mut body);
    let after_replay = body.body().clone();
    let stage_ctx = pipeline::StageContext {
        state,
        session_toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lesson_snapshot,
        session_id,
        cwd: if state.persist().is_some() && place.is_none() {
            ""
        } else {
            &signals.cwd
        },
        project_id,
        turn_origin,
        request_id,
        is_tool_loop: signals.is_tool_loop,
        subagent_persona: signals.subagent_persona.as_deref(),
        has_agent_id: signals.claude_code_agent_id.is_some(),
    };
    pipeline::held::begin(&stage_ctx, &after_replay).await;
    let (prompt, headers) = (&signals.human_prompt, &signals.request_headers);
    pipeline::prompt_turn::count(&stage_ctx, body_bytes, prompt, headers);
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
        injected,
        mut manifest,
        reply,
    } = body.into_parts();

    let drained = {
        let mut bk = crate::reminders::inject::InjectBookkeeping {
            post_filter_body: &mut post_filter_body,
            filtered_stored: &mut filtered_stored,
            filter_applied: &mut filter_applied,
            request_id,
        };
        steerer::stage::drain(state, session_id, turn_origin, &mut bk, &mut manifest).await
    };
    let bodies = [&original, &after_replay, &post_filter_body];
    let (recorded_at, awaited_answer) = record_replay(state, &lane, replay, bodies, &reply);
    let injected_reminders = CarriedReminders::new(state, session_id, drained, recorded_at);

    let mut body = pipeline::StageBody::from_parts(pipeline::StageBodyParts {
        original,
        body: post_filter_body,
        filtered_stored,
        filter_applied,
        firing_rule_ids,
        injected,
        manifest,
        reply,
    });
    pipeline::run(&pipeline::stages_after_steerer(), &stage_ctx, &mut body).await;
    let held = pipeline::held::observe(&stage_ctx, &mut body);
    let parts = body.into_parts();
    MutationOutcome {
        place,
        post_filter_body: parts.body,
        filter_applied: parts.filter_applied,
        firing_rule_ids: parts.firing_rule_ids,
        injected: parts.injected,
        manifest: parts.manifest,
        injected_reminders,
        awaited_answer,
        held,
    }
}

fn record_replay(
    state: &AppState,
    lane: &str,
    mut replay: RequestReplay,
    [original, replayed, sent]: [&Bytes; 3],
    reply: &crate::conversation::ContinuedReply,
) -> (Option<RecordKey>, Option<AwaitedAnswer>) {
    let recorded_at = if sent == replayed {
        None
    } else {
        replay.capture(&state.injected_replay, lane, (original, sent), reply)
    };
    crate::injected_replay::store::persist(state, lane, replay.changes);
    (recorded_at, replay.awaited_answer)
}
