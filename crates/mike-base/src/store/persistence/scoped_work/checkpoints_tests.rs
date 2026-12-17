use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::scoped_work::{ActorId, Executor, SubjectRef, WorkClaim, WorkKey};
use crate::store::persistence::scoped_work::inputs::Completion;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_machine, seed_project,
};

struct Thread {
    persist: PersistHandle,
    db: TestDbHandle,
    input: Input,
}

async fn claimed(persist: &PersistHandle) -> anyhow::Result<Input> {
    let project = seed_project(persist.pool(), &format!("/srv/{}", Uuid::new_v4())).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    let session_uuid = Uuid::new_v4();
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(session_uuid)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    let boot_id: i64 = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, instance_id, boot_generation, build_version,
                                  build_sha, db_tier, open_links, boot_load_ms)
         VALUES ($1, 'test', gen_random_uuid(), 'test', 'test', 'shared', '[]', 0) RETURNING id",
    )
    .bind(machine)
    .fetch_one(persist.pool())
    .await?;
    sqlx::query(
        "SELECT state.queue_session_input($1,'fleet_steerer','response',1,NULL,NULL,now())",
    )
    .bind(session)
    .execute(persist.pool())
    .await?;
    let (id, item): (i64, i64) = sqlx::query_as(
        "UPDATE state.session_work w
            SET status='running', fence=1, claimed_generation=w.pending_generation,
                claim_machine_uuid=$2, claim_boot_id=$3, claim_expires_at=now()+interval '5 minutes'
           FROM state.session_inputs i
          WHERE i.work_id=w.id AND w.session_id=$1 RETURNING w.id,i.id",
    )
    .bind(session)
    .bind(machine)
    .bind(boot_id)
    .fetch_one(persist.pool())
    .await?;
    Ok(Input {
        claim: WorkClaim {
            id,
            key: WorkKey {
                subject: SubjectRef::Session(session),
                actor: ActorId {
                    kind: "fleet_steerer".to_owned(),
                    instance: "default".to_owned(),
                },
                purpose: "steering".to_owned(),
            },
            generation: 1,
            fence: 1,
            executor: Executor { machine, boot_id },
            expires_at: Utc::now(),
            input_turn_id: None,
            input_changed_at: Utc::now(),
        },
        item,
        revision: 1,
        event: "response".to_owned(),
        source_id: 1,
        request_id: None,
        failures: 0,
        session_uuid,
        answers: None,
        paid_call: None,
    })
}

async fn thread() -> anyhow::Result<Thread> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = db.persist().await?;
    let input = claimed(&persist).await?;
    Ok(Thread { persist, db, input })
}

fn version(name: &str, read_calls: Vec<i64>) -> NewCheckpoint {
    NewCheckpoint {
        through_request_id: 7,
        through_ord: 2,
        rubric: "v4".to_owned(),
        model: "test/model".to_owned(),
        read_calls,
        body: json!({ "name": name }),
        ..NewCheckpoint::default()
    }
}

#[tokio::test]
async fn two_saves_from_one_version_leave_one_winner() -> anyhow::Result<()> {
    let Thread { persist, db, input } = thread().await?;
    assert_eq!(persist.latest_checkpoint(input.claim.id).await?, None);
    let first = version("first", vec![1, 2]);
    assert_eq!(input.save_portion(&persist, 0, &first).await?, 1);
    let late = input
        .save_portion(&persist, 0, &version("late", vec![3]))
        .await;
    assert!(
        matches!(late, Err(PersistError::DataInvariant(_))),
        "{late:?}"
    );
    let saved = persist
        .latest_checkpoint(input.claim.id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no version"))?;
    assert_eq!((saved.version, saved.input_done), (1, false));
    assert_eq!(saved.body["name"], "first");
    let before = saved.created_at - chrono::Duration::seconds(1);
    assert_eq!(
        persist.checkpoint_as_of(input.claim.id, before).await?,
        None
    );
    db.cleanup().await
}

#[tokio::test]
async fn an_input_ends_with_one_final_version_and_none_after_it() -> anyhow::Result<()> {
    let Thread { persist, db, input } = thread().await?;
    let mut tx = persist.pool().begin().await?;
    input.lock(&mut tx).await?;
    input
        .save_checkpoint_on(&mut tx, 0, &version("final", vec![1]))
        .await?;
    let twice = input
        .save_checkpoint_on(&mut tx, 1, &version("again", vec![2]))
        .await;
    assert!(matches!(twice, Err(PersistError::Database(_))), "{twice:?}");
    tx.rollback().await?;

    let mut tx = persist.pool().begin().await?;
    input.lock(&mut tx).await?;
    input
        .save_checkpoint_on(&mut tx, 0, &version("final", vec![1]))
        .await?;
    input
        .complete_on(&mut tx, Completion::Accepted("evaluated", input.item))
        .await?;
    tx.commit().await?;
    let late = input
        .save_portion(&persist, 1, &version("late", vec![2]))
        .await;
    assert!(
        matches!(late, Err(PersistError::DataInvariant(_))),
        "{late:?}"
    );
    db.cleanup().await
}
