use bytes::Bytes;

use crate::extract::request::TurnOrigin;
use crate::features_settings::RemindersOverlay;
use crate::held_blocks::BlockKey;
use crate::lesson_delivery::audience;
use crate::lesson_delivery::holdings::spawn_record_holdings;
use crate::lesson_delivery::supply_tally::spawn_record_supply;
use crate::lesson_worker::relevance::embed_step_now;
use crate::pipeline::{RequestStage, StageBody, StageContext, is_session_own_lane};
use crate::reminders::session_lessons::{
    SessionLessonsRequest, apply_session_lessons_counted, has_candidates,
};
use crate::reminders::session_lessons_query::{Steps, captured, conversation_ask};
use crate::reminders::stage::{StageManifestCodes, record_outcome_without_body_change};
use crate::reminders::{RemindersConfig, RemindersOutcome};
use crate::wire::manifest::AppliedStage;
use crate::wire::system_reminder::Producer;

const SESSION_LESSONS_CODES: StageManifestCodes = StageManifestCodes {
    stage: "session_lessons",
    policy_id: "session_lessons",
    delivered_out_of_band: "session_lessons_delivered_out_of_band",
    nothing_to_inject: "session_lessons_nothing_to_inject",
    source_finding_ids_are_lesson_ids: true,
};

pub struct SessionLessonsStage;

fn hold(
    ctx: &StageContext<'_>,
    route: &'static str,
    lessons: &[(i64, i32)],
    carrier: Option<&BlockKey>,
) {
    let holdings = ctx.lesson_snapshot.relevance.holdings();
    let fresh = match carrier {
        Some(key) => holdings.hold_carried(ctx.session_id, lessons, key),
        None => holdings.hold(ctx.session_id, lessons),
    };
    spawn_record_holdings(ctx.state, ctx.session_id, route, fresh, carrier);
}

fn lessons_block(reminder_text: &str) -> Option<BlockKey> {
    crate::held_blocks::scan::blocks_in(reminder_text)
        .into_iter()
        .find(|key| key.source == Producer::Lessons.source())
}

fn record_injected(ctx: &StageContext<'_>, outcome: &RemindersOutcome) {
    let (RemindersOutcome::Appended {
        source_finding_ids,
        reminder_text,
        ..
    }
    | RemindersOutcome::DeliveredOutOfBand {
        source_finding_ids,
        reminder_text,
        ..
    }) = outcome
    else {
        return;
    };
    let given = crate::lesson_delivery::revisions_of(
        ctx.lesson_snapshot,
        ctx.project_id,
        source_finding_ids,
    );
    hold(ctx, "proxy", &given, lessons_block(reminder_text).as_ref());
}

fn record_already_present(ctx: &StageContext<'_>, body: &mut StageBody) {
    if !matches!(
        ctx.turn_origin,
        TurnOrigin::Primary | TurnOrigin::PrimaryFirst
    ) {
        return;
    }
    let tagged =
        crate::lesson_delivery::tagged_in_body(ctx.lesson_snapshot, ctx.project_id, body.body());
    hold(ctx, "body", &tagged, None);
    let present = crate::lesson_delivery::already_present_ids(
        ctx.lesson_snapshot,
        ctx.session_id,
        ctx.project_id,
    );
    if present.is_empty() {
        return;
    }
    body.decline(
        "session_lessons",
        "session_lessons_already_present",
        serde_json::json!({ "lesson_ids": present }),
    );
}

#[async_trait::async_trait]
impl RequestStage for SessionLessonsStage {
    fn name(&self) -> &'static str {
        "lessons"
    }

    fn enabled(&self, ctx: &StageContext<'_>) -> bool {
        ctx.session_toggles
            .features
            .get::<RemindersOverlay>()
            .inject_lessons
            && is_session_own_lane(ctx)
    }

    async fn apply(&self, ctx: &StageContext<'_>, body: &mut StageBody) {
        if crate::lesson_delivery::client_holds_lessons(ctx.state, ctx.session_id) {
            body.record_unchanged(
                "session_lessons",
                "session_lessons",
                "session_lessons_held_by_client",
            );
            return;
        }
        record_already_present(ctx, body);
        let reminders = ctx.session_toggles.features.get::<RemindersOverlay>();
        let cfg = RemindersConfig {
            enabled: ctx.session_toggles.reminders,
            inject_lessons: reminders.inject_lessons,
            max_lessons_to_inject: reminders.max_lessons_to_inject,
        };
        let push_deps = ctx.state.push_deps();
        let floor = ctx
            .state
            .decider(crate::reminders::supply_floor::POINT)
            .map(crate::llm::decisions::point::Decider::inline);
        let ask = conversation_ask(body.body(), &captured(ctx).await, Steps::Newest);
        let project = ctx.project_id;
        if ctx.is_tool_loop
            && project.is_some()
            && has_candidates(ctx.lesson_snapshot, ctx.session_id, project)
        {
            embed_step_now(
                &ctx.lesson_snapshot.relevance,
                &ctx.state.embedding_service,
                (&ask.query, &ask.step),
            )
            .await;
        }
        let audience =
            audience::of_session(ctx.state.persist(), ctx.session_id, Some(ctx.cwd)).await;
        let counted = apply_session_lessons_counted(
            SessionLessonsRequest {
                body_bytes: body.body(),
                session_id: ctx.session_id,
                project_id: ctx.project_id,
                is_tool_loop: ctx.is_tool_loop,
                turn_origin: ctx.turn_origin,
                snapshot: ctx.lesson_snapshot,
                cfg: &cfg,
                recall_injector_enabled: ctx.session_toggles.recall_injector,
                request_id: ctx.request_id,
                push_deps: &push_deps,
                audience,
            },
            &ask,
            floor.as_ref(),
        )
        .await;
        if let Some(supply) = counted.supply {
            spawn_record_supply(ctx.state, ctx.session_id, "proxy", supply);
        }
        let outcome = counted.outcome;
        record_injected(ctx, &outcome);
        let RemindersOutcome::Appended {
            body: new_body,
            reminder_text,
            source_finding_ids: injected_lesson_ids,
            ..
        } = outcome
        else {
            record_outcome_without_body_change(body, &SESSION_LESSONS_CODES, &outcome);
            return;
        };
        let new_bytes = Bytes::from(new_body);
        tracing::debug!(
            request_id = %ctx.request_id,
            session_id = %ctx.session_id,
            lesson_reminder_len = reminder_text.len(),
            lesson_ids = ?injected_lesson_ids,
            "lessons injected <system-reminder> block at session start"
        );
        body.merge_lesson_ids(injected_lesson_ids);
        body.merge_topics(crate::recall_injector::client_topics::proxy_note_topics(
            &reminder_text,
        ));
        body.rewrite(
            new_bytes.clone(),
            AppliedStage {
                stage: "session_lessons",
                policy_id: "session_lessons",
                policy_version: 1,
                resolved_parameters: serde_json::json!({ "reminder_text_len": reminder_text.len() }),
                new_bytes: new_bytes.as_ref(),
                targets: Vec::new(),
                reason_code: "session_lessons_injected",
                detail: Some(format!(
                    "injected {} bytes of lesson text",
                    reminder_text.len()
                )),
            },
        );
    }
}
