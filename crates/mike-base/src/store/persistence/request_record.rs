use std::borrow::Cow;
use std::time::{Duration, Instant};

use super::agent_instance_capture::{self, InstancePlan};
use super::opening_launch::{
    PromptSighting, driven_by_a_program, session_prompt_facts, user_agent,
};
use super::request_record_insert::{FinalColumns, insert_final_request_row};
use super::request_record_parts;
use super::request_record_turn::{TurnFacts, TurnPlan, plan_turn, write_turn_plan};
use super::request_snapshot_prep::SnapshotPrep;
use super::request_write::{RequestEnvelopePrep, resolve_capture_session_and_project};
use super::request_write_message_bridge::{BridgePlan, plan_message_bridge};
use super::row_gate::RowState;
use super::session_tree::SightedVia;
use super::turn_lifecycle::inheritance::InheritanceFacts;
use super::{PersistError, PersistHandle, session_locks};
use crate::store::models::{InterceptedRequest, RequestId, RequestStatus, is_fallback};
use crate::wire::genuine::SessionPromptFacts;
use crate::wire::genuine::disposition::TurnDisposition;

const PREDECESSOR_WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeldPolicy {
    #[default]
    Hold,
    HoldForDispatch,
    WriteNow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    Written(RecordedRow),
    HeldForDispatch,
    HeldForPlacement(Instant),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRow {
    pub row_id: i64,
    pub title: Option<String>,
    pub closed_turn_id: Option<i64>,
    pub resolved_dispatch_ids: Vec<String>,
}

struct Planned {
    session_db_id: i64,
    project_id: i64,
    instance: Option<InstancePlan>,
    bridge: Option<BridgePlan>,
    request_number: Option<i64>,
    correction_request_id: Option<i64>,
    prompt: SessionPromptFacts,
    turn: TurnPlan,
}

impl PersistHandle {
    pub async fn record_request(
        &self,
        req: &InterceptedRequest,
        held: HeldPolicy,
    ) -> Result<Recorded, PersistError> {
        crate::metrics::time_db("record_request", async move {
            let key = req.id;
            if let Some(recorded) = self.held_behind_predecessor(req, held).await {
                self.mark_recorded_hold(key, req, &recorded);
                return Ok(recorded);
            }
            let req = self.with_row_id(req).await?;
            let clean = super::text_sanitize::request_with_clean_text(req.as_ref());
            let recorded = self.write_recorded(clean.as_ref(), held).await;
            match &recorded {
                Ok(Recorded::Written(row)) => self.after_recorded(key, clean.as_ref(), row).await,
                Ok(hold) => self.mark_recorded_hold(key, clean.as_ref(), hold),
                Err(_) => self.note_capture_write_failed(),
            }
            recorded
        })
        .await
    }

    fn mark_recorded_hold(&self, key: RequestId, req: &InterceptedRequest, recorded: &Recorded) {
        if !matches!(recorded, Recorded::Written(_)) {
            self.note_capture_held(req.created_at);
        }
        match recorded {
            Recorded::HeldForDispatch => self.mark_held_for_dispatch(key, true),
            Recorded::HeldForPlacement(_) => self.mark_held_for_placement(key),
            Recorded::Written(_) => {}
        }
    }

    async fn held_behind_predecessor(
        &self,
        req: &InterceptedRequest,
        held: HeldPolicy,
    ) -> Option<Recorded> {
        let predecessor = req.thread.as_ref().and_then(|link| link.predecessor)?;
        match self
            .wait_for_request_row(predecessor, PREDECESSOR_WAIT)
            .await
        {
            RowState::HeldForDispatch if held != HeldPolicy::WriteNow => {
                Some(Recorded::HeldForDispatch)
            }
            RowState::HeldForPlacement if held == HeldPolicy::Hold => {
                let wait = self
                    .unplaced_request_wait()
                    .unwrap_or(super::PLACEMENT_WAIT);
                Some(Recorded::HeldForPlacement(Instant::now() + wait))
            }
            _ => None,
        }
    }

    async fn with_row_id<'a>(
        &self,
        req: &'a InterceptedRequest,
    ) -> Result<Cow<'a, InterceptedRequest>, PersistError> {
        if !is_fallback(req.id.as_u64()) {
            return Ok(Cow::Borrowed(req));
        }
        let mut owned = req.clone();
        owned.id = RequestId::from_raw(self.reserve_late_request_id().await? as u64);
        Ok(Cow::Owned(owned))
    }

    async fn write_recorded(
        &self,
        req: &InterceptedRequest,
        held: HeldPolicy,
    ) -> Result<Recorded, PersistError> {
        let prep = RequestEnvelopePrep::compute(req)?;
        let snapshot = SnapshotPrep::compute(req)?;
        let sighting = self
            .sighting_of(&req.session_id, SightedVia::Snapshot)?
            .with_message_count(Some(req.message_count as i32));
        let ticket = self.admission_ticket(sighting.session_uuid);
        let session_epoch = self.session_epoch();
        let mut tx = self.pool.begin().await?;
        let admission = resolve_capture_session_and_project(&mut tx, req, sighting).await?;
        if held == HeldPolicy::Hold
            && let Some(until) = self.placement_wait(&mut tx, req, &admission).await?
        {
            tx.commit().await?;
            return Ok(Recorded::HeldForPlacement(until));
        }
        let planned = self
            .plan_record(&mut tx, req, admission.ids(), held)
            .await?;
        let Some(planned) = planned else {
            tx.rollback().await?;
            return Ok(Recorded::HeldForDispatch);
        };
        insert_final_request_row(
            &mut tx,
            req,
            &prep,
            &final_columns(req, &prep, &snapshot, &planned),
        )
        .await?;
        agent_instance_capture::write_inline_agent_instance(
            &mut tx,
            planned.instance.as_ref(),
            planned.session_db_id,
            prep.request_id,
        )
        .await?;
        let dependents = request_record_parts::write_dependents(
            &mut tx,
            self,
            req,
            (planned.session_db_id, prep.request_id),
            planned.bridge.as_ref(),
        )
        .await?;
        let response =
            request_record_parts::write_response(&mut tx, req, &snapshot, dependents.lost_blocks)
                .await?;
        let facts = turn_facts(req, &planned, prep.request_id);
        write_turn_plan(
            &mut tx,
            &facts,
            &planned.turn,
            req.response_body.as_deref(),
            req.is_streaming,
        )
        .await?;
        tx.commit().await?;
        self.remember_committed_session(session_epoch, &req.session_id, planned.session_db_id);
        self.publish_admitted_place(&req.session_id, ticket, &admission);
        self.roll_session_summary_forward(
            planned.session_db_id,
            req,
            &snapshot.status_str,
            response.title.as_deref(),
        )
        .await;
        Ok(Recorded::Written(RecordedRow {
            row_id: prep.request_id,
            title: response.title,
            closed_turn_id: planned.turn.closed_turn_id,
            resolved_dispatch_ids: dependents.dispatch_wire_ids,
        }))
    }

    async fn plan_record(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        req: &InterceptedRequest,
        (session_db_id, project_id): (i64, i64),
        held: HeldPolicy,
    ) -> Result<Option<Planned>, PersistError> {
        let request_db_id = req.id.as_u64() as i64;
        session_locks::lock_request_numbering(tx, session_db_id).await?;
        let instance =
            agent_instance_capture::plan_inline_agent_instance(tx, req, session_db_id).await?;
        let agent_instance_id = instance
            .as_ref()
            .map(InstancePlan::id)
            .or(req.agent_instance_id);
        let mut bridge =
            plan_message_bridge(tx, req, agent_instance_id, session_db_id, request_db_id).await?;
        if let Some(plan) = bridge.as_mut() {
            self.forget_unwritten_predecessor(plan);
        }
        let request_number = match req.request_number {
            Some(number) => Some(number),
            None => Some(super::request_admission::next_request_number(tx, session_db_id).await?),
        };
        let prompt = session_prompt_facts(
            &mut **tx,
            &PromptSighting {
                user_agent: user_agent(req),
                driven: driven_by_a_program(req),
                first_of_session: req.turn_origin == "primary_first",
                session_db_id,
                request_db_id,
            },
        )
        .await?;
        let mut planned = Planned {
            session_db_id,
            project_id,
            instance,
            bridge,
            request_number,
            correction_request_id: self.written_correction(req),
            prompt,
            turn: TurnPlan::default(),
        };
        let facts = turn_facts(req, &planned, request_db_id);
        planned.turn = plan_turn(tx, &facts).await?;
        if planned.turn.waits_for_dispatch && held != HeldPolicy::WriteNow {
            return Ok(None);
        }
        Ok(Some(planned))
    }

    fn written_correction(&self, req: &InterceptedRequest) -> Option<i64> {
        req.correction_request_id
            .filter(|id| !is_fallback(*id))
            .filter(|id| !self.request_row_pending(RequestId::from_raw(*id)))
            .and_then(|id| i64::try_from(id).ok())
    }

    fn forget_unwritten_predecessor(&self, plan: &mut BridgePlan) {
        let Some(predecessor) = plan.predecessor_request_id() else {
            return;
        };
        if self.request_row_pending(RequestId::from_raw(predecessor as u64)) {
            tracing::warn!(
                predecessor_request_id = predecessor,
                "the predecessor request is not recorded yet; this request is written without it"
            );
            plan.forget_predecessor();
        }
    }

    async fn after_recorded(&self, key: RequestId, req: &InterceptedRequest, row: &RecordedRow) {
        self.note_capture_write(req.created_at);
        self.request_row_written(key, row.row_id).await;
        self.reconcile_after_commit(row.row_id, &row.resolved_dispatch_ids, false)
            .await;
    }
}

fn final_columns<'a>(
    req: &'a InterceptedRequest,
    prep: &'a RequestEnvelopePrep<'_>,
    snapshot: &'a SnapshotPrep,
    planned: &'a Planned,
) -> FinalColumns<'a> {
    let bridge = planned.bridge.as_ref();
    FinalColumns {
        session_db_id: planned.session_db_id,
        project_id: planned.project_id,
        status_code: snapshot.status_code,
        request_number: planned.request_number,
        predecessor_request_id: bridge.and_then(BridgePlan::predecessor_request_id),
        predecessor_rule: bridge.and_then(BridgePlan::predecessor_rule),
        agent_instance_id: planned
            .instance
            .as_ref()
            .map(InstancePlan::id)
            .or(req.agent_instance_id),
        operator_turn_id: planned.turn.join,
        correction_request_id: planned.correction_request_id,
        sent_envelope: bridge
            .and_then(|b| b.sent.envelope.as_deref())
            .or(prep.sent_envelope.as_deref()),
        sent_message_count: bridge.and_then(|b| b.sent.count),
    }
}

fn turn_facts<'a>(
    req: &'a InterceptedRequest,
    planned: &Planned,
    request_db_id: i64,
) -> TurnFacts<'a> {
    let has_agent_id = req.claude_code_agent_id.is_some();
    let aborted = matches!(req.status, RequestStatus::Error(_));
    let disposition = super::turn_lifecycle::disposition_for_request(req, planned.prompt);
    TurnFacts {
        inheritance: InheritanceFacts {
            session_db_id: planned.session_db_id,
            request_db_id,
            agent_instance_id: planned
                .instance
                .as_ref()
                .map(InstancePlan::id)
                .or(req.agent_instance_id),
            claude_code_agent_id: req.claude_code_agent_id.as_deref(),
            claude_code_prompt_id: request_record_parts::claude_code_prompt_id(req),
            subagent_origin: agent_instance_capture::is_subagent_origin(&req.turn_origin),
            created_at: req.created_at,
        },
        project_id: planned.project_id,
        disposition: if aborted
            && has_agent_id
            && agent_instance_capture::is_subagent_origin(&req.turn_origin)
        {
            TurnDisposition::Ignore
        } else {
            disposition
        },
        human_prompt: &req.human_prompt,
        subagent_persona: req.subagent_persona.as_deref(),
        inherits_turn: agent_instance_capture::inherits_dispatch_turn(req),
        abort_closes_the_turn: !req.intercepted
            && !has_agent_id
            && matches!(req.turn_origin.as_str(), "primary" | "primary_first"),
        aborted,
    }
}
