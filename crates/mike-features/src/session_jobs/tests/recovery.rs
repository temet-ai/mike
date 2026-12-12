use super::*;
use crate::judge_worker::session_poll::{digest::JudgeVerdict, effects};
use crate::steerer::fleet::accepted::{Delivery, prepare_delivery};
use crate::store::models::ReminderSource;
use crate::store::persistence::operator_turns::projection::{ProjectionMode, ProjectionParams};
use crate::store::persistence::scoped_work::inputs::Step;

pub(super) async fn make_due(db: &PersistHandle, job: &Input) -> anyhow::Result<()> {
    sqlx::query!(
        "WITH due AS (UPDATE state.session_inputs SET due_at=now() WHERE id=$1 RETURNING work_id)
         UPDATE state.session_work SET due_at=now() WHERE id IN (SELECT work_id FROM due)",
        job.item
    )
    .execute(db.pool())
    .await?;
    Ok(())
}

async fn restart(db: &PersistHandle, job: &Input) -> anyhow::Result<Input> {
    sqlx::query!(
        "UPDATE state.session_work SET claim_expires_at=now()-interval '1 second' WHERE id=$1",
        job.claim.id
    )
    .execute(db.pool())
    .await?;
    let actor = &job.claim.key.actor.kind;
    db.recover_session_work(actor).await?;
    make_due(db, job).await?;
    let owner = boot(db, job.claim.executor.machine).await?;
    let recovered = take(db, actor, owner).await?;
    assert_eq!(recovered.item, job.item);
    assert!(recovered.claim.fence > job.claim.fence);
    assert_ne!(recovered.claim.executor.boot_id, job.claim.executor.boot_id);
    Ok(recovered)
}

async fn take(db: &PersistHandle, actor: &str, owner: Executor) -> anyhow::Result<Input> {
    db.eval()
        .claim_input(actor, owner, Selection::default())
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing {actor} input"))
}

#[tokio::test]
async fn late_older_evidence_precedes_an_inflight_successor_after_restart() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (sid, _) = fx.session("interactive").await?;
    let db = &fx.persist;
    fx.enqueue(sid, 30).await?;
    let late = fx.take().await?;
    fx.enqueue(sid, 10).await?;
    assert!(
        !late
            .finish(db, Completion::Accepted("overtook", 30))
            .await?
    );
    let first = fx.take().await?;
    assert_eq!(first.source_id, 10);
    assert!(first.finish(db, Completion::Failure("backoff")).await?);
    let peer = executor(db).await?;
    assert!(
        db.eval()
            .claim_input("probe", peer, Selection::default())
            .await?
            .is_none()
    );
    make_due(db, &first).await?;
    let retry = take(db, "probe", peer).await?;
    assert_eq!(retry.item, first.item);
    assert!(retry.finish(db, Completion::Accepted("stored", 10)).await?);
    let next = fx.take().await?;
    assert_eq!(next.item, late.item);
    assert!(next.finish(db, Completion::Accepted("stored", 30)).await?);
    fx.db.cleanup().await
}

async fn set_host(db: &PersistHandle, sid: i64, machine: Uuid) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE sessions.sessions SET machine_uuid=$2 WHERE id=$1",
        sid,
        machine
    )
    .execute(db.pool())
    .await?;
    Ok(())
}

async fn seed_output(
    conn: &mut sqlx::PgConnection,
    sid: i64,
    request: i64,
    item: i64,
) -> anyhow::Result<(i64, Uuid)> {
    let uuid = Uuid::new_v4();
    let id = sqlx::query_scalar!(
        "WITH enrol AS (
           INSERT INTO steering.enrolments (session_id,steerer_id,mode_id,authority_id,enrolled_by)
           SELECT $1,st.id,m.id,a.id,'auto' FROM steering.steerers st
           CROSS JOIN steering.modes m CROSS JOIN steering.authorities a
           WHERE st.name='turn-guard' AND m.code='drive' AND a.code='command'
           RETURNING id,steerer_id,mode_id,authority_id)
         INSERT INTO steering.interventions
             (steerer_id,enrolment_id,session_id,verdict_id,mode_id,authority_id,uuid,expires_at,payload_text)
         SELECT e.steerer_id,e.id,$1,v.id,e.mode_id,e.authority_id,$2,now()+interval '1 hour','nudge'
         FROM enrol e CROSS JOIN steering.verdicts v WHERE v.code='fired' RETURNING id",sid,uuid
    ).fetch_one(&mut *conn).await?;
    sqlx::query!(
        "INSERT INTO state.steering_output(request_id,event,input_id,intervention_id,payload,advisory,push)
         VALUES($1,'response',$2,$3,'nudge',false,false)",request,item,id
    ).execute(conn).await?;
    Ok((id, uuid))
}

async fn seed_delivery(fx: &Fixture, sid: i64) -> anyhow::Result<(i64, Uuid)> {
    let db = &fx.persist;
    let request = sqlx::query_scalar!(
        "SELECT end_request_id FROM memory.operator_turns WHERE session_id=$1 LIMIT 1",
        sid
    )
    .fetch_one(db.pool())
    .await?;
    fx.enqueue(sid, request).await?;
    let mut job = fx.take().await?;
    job.request_id = Some(request);
    let mut tx = db.pool().begin().await?;
    job.lock(&mut tx).await?;
    let (id, uuid) = seed_output(&mut tx, sid, request, job.item).await?;
    job.enqueue(
        &mut tx,
        "steering_delivery",
        &Step {
            instance: "default",
            event: "deliver",
            source_id: id,
            deadline: chrono::Utc::now(),
            precedence: 0,
        },
    )
    .await?;
    job.complete_on(&mut tx, Completion::Accepted("intervention", id))
        .await?;
    tx.commit().await?;
    Ok((id, uuid))
}

#[tokio::test]
async fn only_serving_machine_attempts_delivery_and_restart_reconciles_once() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let (sid, _) = fx.session("interactive").await?;
    let host = fx.executor;
    let db = fx.persist.clone().as_machine(host.machine);
    let peer = executor(&db).await?;
    set_host(&db, sid, host.machine).await?;
    let (id, uuid) = seed_delivery(&fx, sid).await?;
    let actor = "steering_delivery";
    assert!(
        db.eval()
            .claim_input(actor, peer, Selection::default())
            .await?
            .is_none()
    );
    let input = take(&db, actor, host).await?;
    let allow = |_: i64| Some(String::from("turn_guard"));
    set_host(&db, sid, peer.machine).await?;
    assert!(matches!(
        prepare_delivery(&db, &input, allow).await?,
        Delivery::Done(Completion::Wait("delivery_recheck", _))
    ));
    set_host(&db, sid, host.machine).await?;
    let before = restart(&db, &input).await?;
    let Delivery::Local(reminder, false) = prepare_delivery(&db, &before, allow).await? else {
        anyhow::bail!("serving machine did not get the reminder")
    };
    assert!(
        matches!(reminder.source, ReminderSource::Steerer{intervention_uuid,..} if intervention_uuid==uuid.to_string())
    );
    let after = restart(&db, &before).await?;
    assert!(matches!(
        prepare_delivery(&db, &after, allow).await?,
        Delivery::Done(Completion::Wait("uncertain_delivery", _))
    ));
    sqlx::query!(
        "UPDATE steering.interventions SET pushed_at=now() WHERE id=$1",
        id
    )
    .execute(db.pool())
    .await?;
    assert!(matches!(prepare_delivery(&db,&after,allow).await?,
        Delivery::Done(Completion::Accepted("delivery_observed",seen)) if seen==id));
    assert!(
        db.eval()
            .claim_input(actor, host, Selection::default())
            .await?
            .is_none()
    );
    fx.db.cleanup().await
}

async fn save_result(fx: &Fixture, sid: i64, text: &str) -> anyhow::Result<Input> {
    use crate::store::persistence::judge::{SessionVerdictInsert, insert_session_verdict};
    sqlx::query!(
        "SELECT state.queue_session_input($1,'session_judge','digest',0,NULL,NULL,now())",
        sid
    )
    .execute(fx.persist.pool())
    .await?;
    let job = take(&fx.persist, "session_judge", fx.executor).await?;
    let mut tx = fx.persist.pool().begin().await?;
    job.lock(&mut tx).await?;
    let verdict = JudgeVerdict {
        outcome: "success".into(),
        quality_score: 1.0,
        quality_unknown: false,
        rationale: text.into(),
        overview: text.into(),
        topics: vec![text.into()],
        learnings: vec![text.into()],
    };
    let id = insert_session_verdict(
        &mut *tx,
        SessionVerdictInsert {
            session_db_id: sid,
            outcome_id: 2,
            quality_score: Some(1.0),
            rationale: Some(text),
            judge_model: "fixture",
            rubric_version: 1,
            judged_at: chrono::Utc::now(),
            bundle_id: None,
        },
    )
    .await?;
    effects::save(tx, &job, Some(id), &verdict, &[], &[]).await?;
    take(&fx.persist, "judge_effect", fx.executor).await
}

#[tokio::test]
async fn expired_publication_cannot_overwrite_recovered_summary_or_knowledge() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let (sid, uuid) = fx.session("interactive").await?;
    let db = &fx.persist;
    let params = ProjectionParams {
        live_bundle_id: 0,
        confidence_threshold: 0.0,
        mode: ProjectionMode::Apply,
        session_judge_live_bundle_id: 0,
    };
    let stale = save_result(&fx, sid, "earlier").await?;
    let recovered = restart(db, &stale).await?;
    assert!(effects::publish(db, &stale, &params).await.is_err());
    assert!(db.fetch_session_overview_text(sid).await?.is_none());
    effects::publish(db, &recovered, &params).await?;
    let first = db.fetch_session_overview_text(sid).await?;
    assert_eq!(first.map(|r| r.0).as_deref(), Some("earlier"));
    let newer = save_result(&fx, sid, "latest").await?;
    effects::publish(db, &newer, &params).await?;
    assert!(effects::publish(db, &stale, &params).await.is_err());
    let row = sqlx::query!(
        r#"SELECT s.overview,k.topics,k.learnings,
            (SELECT count(*) FROM state.session_judge_effects) AS "owed!",
            (SELECT count(*) FROM state.session_calls) AS "calls!",
            (SELECT count(*) FROM session_judges.verdicts WHERE session_id=s.id) AS "saved!",
            (SELECT rationale FROM session_judges.verdicts WHERE id=k.verdict_id) AS "rationale?"
         FROM sessions.sessions s JOIN memory.session_knowledge k ON k.session_id=s.session_uuid
         WHERE s.session_uuid=$1"#,
        uuid
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!(row.overview.as_deref(), Some("latest"));
    assert_eq!(row.topics, ["latest"]);
    assert_eq!(row.learnings, ["latest"]);
    assert_eq!((row.owed, row.calls, row.saved), (0, 0, 2));
    assert_eq!(row.rationale.as_deref(), Some("latest"));
    fx.db.cleanup().await
}
