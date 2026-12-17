use crate::scoped_work::execution;
use crate::state::AppState;
use crate::store::models::{ProxyEvent, ReminderSource, SystemReminder};
use crate::store::persistence::scoped_work::checkpoints::NewCheckpoint;
use crate::store::persistence::scoped_work::inputs::{Completion, Input, Step};
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::steering_evaluations::{EvaluationVerdict, resolve::resolve_on};
use crate::store::persistence::{PersistError, PersistHandle};
use chrono::Utc;
use std::cell::RefCell;
use uuid::Uuid;

type Insert = sqlx::query::QueryScalar<'static, sqlx::Postgres, i64, sqlx::postgres::PgArguments>;

struct Resolution {
    id: Uuid,
    fired: bool,
    intervention: Option<Uuid>,
    verdict: Option<EvaluationVerdict>,
}

#[derive(Default)]
struct Prepared {
    insert: Option<Insert>,
    resolutions: Vec<Resolution>,
    payload: Option<String>,
    advisory: bool,
    push: bool,
    event: Option<ProxyEvent>,
    assessment: Option<(i32, NewCheckpoint)>,
}

tokio::task_local! {static OUTPUT:RefCell<Prepared>;}

pub(crate) fn active() -> bool {
    OUTPUT.try_with(|_| ()).is_ok()
}

pub(super) fn has_output() -> bool {
    OUTPUT
        .try_with(|p| p.borrow().insert.is_some())
        .unwrap_or(false)
}

pub(crate) fn intervention(insert: Insert) {
    OUTPUT.with(|p| p.borrow_mut().insert = Some(insert));
}

pub(crate) fn resolution(
    id: Uuid,
    fired: bool,
    intervention: Option<Uuid>,
    verdict: Option<EvaluationVerdict>,
) {
    OUTPUT.with(|p| {
        p.borrow_mut().resolutions.push(Resolution {
            id,
            fired,
            intervention,
            verdict,
        })
    });
}

pub(super) fn assessment(expected_version: i32, new: NewCheckpoint) {
    OUTPUT.with(|p| p.borrow_mut().assessment = Some((expected_version, new)));
}

pub(super) fn broadcast(event: ProxyEvent) {
    OUTPUT.with(|p| p.borrow_mut().event = Some(event));
}

pub(super) fn deliver(reminder: &SystemReminder, push: bool) {
    OUTPUT.with(|p| {
        let mut p = p.borrow_mut();
        p.payload = Some(reminder.payload.clone());
        p.advisory = matches!(
            reminder.source,
            ReminderSource::Steerer { advisory: true, .. }
        );
        p.push = push;
    });
}

pub(super) async fn run<F>(
    ctx: &super::context::FleetCtx,
    db: &PersistHandle,
    job: &Input,
    f: F,
) -> Result<Completion, PersistError>
where
    F: Future<Output = Result<Completion, PersistError>>,
{
    OUTPUT
        .scope(RefCell::default(), async {
            let done = f.await?;
            if let Some(blocked) = execution::blocked() {
                return Ok(blocked);
            }
            if !matches!(done, Completion::Empty) {
                return Ok(done);
            }
            let mut output = OUTPUT.with(RefCell::take);
            let mut tx = db.pool().begin().await?;
            job.lock(&mut tx).await?;
            let result = output.commit(&mut tx, job).await?;
            output.save_assessment(&mut tx, job).await?;
            job.complete_on(&mut tx, result).await?;
            tx.commit().await?;
            if let Some(mut event) = output.event {
                if let (
                    ProxyEvent::SteeringFired {
                        intervention_id, ..
                    },
                    Completion::Accepted("intervention", id),
                ) = (&mut event, result)
                {
                    *intervention_id = id as u64;
                }
                let _ = ctx.event_tx.send(event);
            }
            Ok(result)
        })
        .await
}

impl Prepared {
    async fn commit(
        &mut self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        job: &Input,
    ) -> Result<Completion, PersistError> {
        let result = if let Some(insert) = self.insert.take() {
            let id = insert.fetch_one(&mut **tx).await?;
            sqlx::query!("INSERT INTO state.steering_output(request_id,event,input_id,intervention_id,payload,advisory,push)
                VALUES($1,$2,$3,$4,$5,$6,$7)",job.request_id,job.event,job.item,id,self.payload,self.advisory,self.push)
                .execute(&mut **tx).await?;
            if self.payload.is_some() {
                job.enqueue(
                    tx,
                    "steering_delivery",
                    &Step {
                        instance: "default",
                        event: "deliver",
                        source_id: id,
                        deadline: Utc::now(),
                        precedence: 0,
                    },
                )
                .await?;
            }
            Completion::Accepted("intervention", id)
        } else {
            Completion::Accepted("evaluated", job.item)
        };
        for r in self.resolutions.drain(..) {
            if !resolve_on(&mut **tx, r.id, r.fired, r.intervention, r.verdict).await? {
                return Err(PersistError::DataInvariant(
                    "evaluation already resolved".into(),
                ));
            }
        }
        Ok(result)
    }

    async fn save_assessment(
        &mut self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        job: &Input,
    ) -> Result<(), PersistError> {
        if let Some((expected_version, new)) = self.assessment.take() {
            job.save_checkpoint_on(tx, expected_version, &new).await?;
        }
        Ok(())
    }
}

pub(crate) enum Delivery {
    Done(Completion),
    Local(SystemReminder, bool),
}

pub(crate) async fn prepare_delivery(
    db: &PersistHandle,
    job: &Input,
    enabled: impl FnOnce(i64) -> Option<String>,
) -> Result<Delivery, PersistError> {
    let machine = job.claim.executor.machine;
    if db.host_machine() != Some(machine) {
        return Ok(Delivery::Done(Completion::Wait("session_host", 15)));
    }
    let Some(row) = sqlx::query!(
        "SELECT i.uuid, i.steerer_id,i.delivered_request_id,i.reverted_at,o.payload,o.attempted_at,o.push,o.advisory,
                e.disenrolled_at
         FROM state.steering_output o JOIN steering.interventions i ON i.id=o.intervention_id
         JOIN steering.enrolments e ON e.id=i.enrolment_id
         WHERE o.intervention_id=$1 AND i.session_id=$2",job.source_id,job.claim.session_id())
        .fetch_optional(db.pool()).await? else {return Ok(Delivery::Done(Completion::Skip))};
    let Some(stale) = db.steerer().intervention_staleness(row.uuid).await? else {
        return Ok(Delivery::Done(Completion::Skip));
    };
    if stale.acked_at.is_some() || row.delivered_request_id.is_some() || stale.pushed_at.is_some() {
        let result = Completion::Accepted("delivery_observed", job.source_id);
        return Ok(Delivery::Done(if job.finish(db, result).await? {
            result
        } else {
            Completion::Skip
        }));
    }
    if stale.superseded
        || stale.expires_at.is_some_and(|t| t <= Utc::now())
        || row.reverted_at.is_some()
        || row.disenrolled_at.is_some()
    {
        return Ok(Delivery::Done(Completion::Skip));
    }
    if row.attempted_at.is_some() {
        return Ok(Delivery::Done(Completion::Wait("uncertain_delivery", 60)));
    }
    let Some(kind) = enabled(row.steerer_id) else {
        return Ok(Delivery::Done(Completion::Skip));
    };
    let mut tx = db.pool().begin().await?;
    job.lock(&mut tx).await?;
    let count = sqlx::query!(
        "UPDATE state.steering_output o SET attempted_at=clock_timestamp()
         FROM steering.interventions i JOIN steering.enrolments e ON e.id=i.enrolment_id
         WHERE o.intervention_id=$1 AND o.attempted_at IS NULL AND i.id=o.intervention_id
           AND i.session_id=$2 AND e.disenrolled_at IS NULL AND i.reverted_at IS NULL
           AND i.acked_at IS NULL AND i.pushed_at IS NULL AND i.delivered_request_id IS NULL
           AND (i.expires_at IS NULL OR i.expires_at>clock_timestamp())
           AND EXISTS (SELECT 1 FROM sessions.sessions s
                        WHERE s.id=$2 AND s.machine_uuid=$3 FOR SHARE)
           AND EXISTS (SELECT 1 FROM state.session_work w
                        WHERE w.id=$4 AND w.claim_expires_at>clock_timestamp())",
        job.source_id,
        job.claim.session_id(),
        machine,
        job.claim.id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if count.rows_affected() != 1 {
        return Ok(Delivery::Done(Completion::Wait("delivery_recheck", 15)));
    }
    let reminder = SystemReminder {
        source: ReminderSource::Steerer {
            kind,
            intervention_uuid: row.uuid.to_string(),
            advisory: row.advisory,
        },
        payload: row.payload.unwrap_or_default(),
    };
    Ok(Delivery::Local(reminder, row.push))
}

pub(crate) async fn send(state: AppState, job: Input) -> Result<Completion, PersistError> {
    let Some(db) = state.persist.as_ref() else {
        return Ok(Completion::Skip);
    };
    let registry = state.steerer_registry.load_full();
    let delivery = prepare_delivery(db, &job, |id| {
        registry
            .enabled()
            .find(|s| s.id == id && !super::steerer_eval::rollout::is_shadow(s))
            .map(|s| s.kind.clone())
    })
    .await?;
    let (reminder, push) = match delivery {
        Delivery::Done(done) => return Ok(done),
        Delivery::Local(reminder, push) => (reminder, push),
    };
    if push {
        let deps = crate::proxy::remote_control::inject::PushDeps {
            persist: state.persist.clone(),
            remote_control_streams: state.remote_control_streams.clone(),
            gate: state.injection_gate.clone(),
            store: state.store.clone(),
        };
        crate::proxy::remote_control::inject::deliver_or_enqueue(&deps, job.session_uuid, reminder)
            .await;
    } else {
        let mut store = state.store.write().await;
        crate::injection::enqueue_if_admitted(
            &state.injection_gate,
            &mut store,
            &job.session_uuid.to_string(),
            reminder,
        );
    }
    Ok(Completion::Wait("awaiting_delivery", 15))
}
