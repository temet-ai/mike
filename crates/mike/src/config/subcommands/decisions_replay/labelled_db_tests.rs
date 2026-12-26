use chrono::{DateTime, Utc};
use serde_json::json;
use uuid::Uuid;

use super::labelled::{SOURCE, load};
use crate::llm::decisions;
use crate::llm::decisions::record::{
    CallResult, DecisionContext, DecisionMode, DecisionSubject, RecordInsert,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_captured_request, seed_project,
};

const POINT: &str = "diagnostic_phrase";
const NO_SUCH_REQUEST: i64 = 999_999_999;

pub(super) struct Captured {
    pub session: i64,
    pub request: i64,
}

pub(super) async fn captured(persist: &PersistHandle, project: i64) -> anyhow::Result<Captured> {
    let uuid = Uuid::new_v4().to_string();
    let pool = persist.pool();
    let request = seed_captured_request(pool, &uuid, project, "primary", b"{}").await?;
    let session = sqlx::query_scalar("SELECT session_id FROM requests.requests WHERE id = $1")
        .bind(request)
        .fetch_one(pool)
        .await?;
    Ok(Captured { session, request })
}

pub(super) async fn leave_out(
    persist: &PersistHandle,
    session: i64,
    turn: Option<i64>,
) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES (gen_random_uuid()::text, '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions
                (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, $2, 'probe_prompt', batch.id FROM batch",
    )
    .bind(session)
    .bind(turn)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn reviewed(persist: &PersistHandle, subject: DecisionSubject) -> anyhow::Result<i64> {
    let mut context = DecisionContext::new(POINT, DecisionMode::On, "diagnostic_phrase_v1");
    context.subject = subject;
    let answered = CallResult {
        outcome: "ok",
        ..CallResult::default()
    };
    let store = decisions::store(persist);
    let id = store
        .insert_decision_record(RecordInsert {
            context: &context,
            model_requested: "small-1",
            state: &json!({"matches": {}}),
            questions: &json!({}),
            request_body: &json!({}),
            result: &answered,
            created_at: None,
        })
        .await?;
    store
        .insert_decision_outcome(id, "right", SOURCE, &json!({}))
        .await?;
    Ok(id)
}

async fn loaded(persist: &PersistHandle) -> anyhow::Result<Vec<i64>> {
    let records = load(persist, POINT, DateTime::<Utc>::UNIX_EPOCH, i64::MAX).await?;
    let mut ids: Vec<i64> = records.iter().map(|record| record.record_id).collect();
    ids.sort_unstable();
    Ok(ids)
}

fn in_session(session: i64) -> DecisionSubject {
    DecisionSubject {
        session_id: Some(session),
        ..DecisionSubject::default()
    }
}

fn of_request(request: i64) -> DecisionSubject {
    DecisionSubject {
        request_id: Some(request),
        ..DecisionSubject::default()
    }
}

#[tokio::test]
async fn load_reads_only_records_whose_sessions_are_all_known_and_none_left_out()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/work/replay").await?;
    let kept = captured(&persist, project).await?;
    let one_turn_out = captured(&persist, project).await?;
    let all_out = captured(&persist, project).await?;
    leave_out(&persist, one_turn_out.session, Some(7)).await?;
    leave_out(&persist, all_out.session, None).await?;

    let by_session = reviewed(&persist, in_session(kept.session)).await?;
    let by_request = reviewed(&persist, of_request(kept.request)).await?;
    let note: Uuid = sqlx::query_scalar(
        "INSERT INTO workspace.session_notes (session_id, title) VALUES ($1, 'report')
         RETURNING note_uuid",
    )
    .bind(kept.session)
    .fetch_one(persist.pool())
    .await?;
    let by_note = DecisionSubject {
        message_uuid: Some(note),
        ..DecisionSubject::default()
    };
    let by_note = reviewed(&persist, by_note).await?;
    let mut refused = Vec::new();
    for subject in [
        in_session(one_turn_out.session),
        of_request(one_turn_out.request),
        in_session(all_out.session),
        DecisionSubject {
            request_id: Some(all_out.request),
            ..in_session(kept.session)
        },
    ] {
        refused.push(reviewed(&persist, subject).await?);
    }
    reviewed(&persist, DecisionSubject::default()).await?;
    reviewed(&persist, of_request(NO_SUCH_REQUEST)).await?;
    reviewed(
        &persist,
        DecisionSubject {
            message_uuid: Some(Uuid::new_v4()),
            ..in_session(kept.session)
        },
    )
    .await?;
    assert_eq!(loaded(&persist).await?, [by_session, by_request, by_note]);

    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now()")
        .execute(persist.pool())
        .await?;
    let known: Vec<i64> = [by_session, by_request, by_note]
        .into_iter()
        .chain(refused)
        .collect();
    assert_eq!(
        loaded(&persist).await?,
        known,
        "used again once let back in"
    );

    sqlx::query("UPDATE decisions.records SET text_withdrawn_at = now() WHERE id = $1")
        .bind(by_session)
        .execute(persist.pool())
        .await?;
    assert_eq!(loaded(&persist).await?, known[1..]);
    persist.pool().close().await;
    db.cleanup().await
}
