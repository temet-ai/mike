use super::*;
use crate::llm::{LlmError, LlmRole, model_ref::Provider};
use crate::store::persistence::state::boots::BootRow;
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, seed_machine, seed_project, seed_session_turns,
};
use uuid::Uuid;
mod account_refused;
mod answers;
mod left_out;
mod recovery;
mod references;
mod standing;
mod turnless;

struct Fixture {
    persist: PersistHandle,
    db: TestDbHandle,
    project: i64,
    executor: Executor,
}

impl Fixture {
    async fn new() -> anyhow::Result<Self> {
        let Some(factory) = TestDb::bootstrap().await? else {
            anyhow::bail!("MIKE_TEST_ADMIN_URL required");
        };
        let db = factory.acquire_isolated().await?;
        let persist = db.persist().await?;
        let project = seed_project(
            persist.pool(),
            &format!("/srv/session-jobs-{}", Uuid::new_v4()),
        )
        .await?;
        let executor = executor(&persist).await?;
        Ok(Self {
            persist,
            db,
            project,
            executor,
        })
    }

    async fn session(&self, kind: &str) -> anyhow::Result<(i64, Uuid)> {
        let session_uuid = Uuid::new_v4();
        let rule = if kind == "print" {
            "entrypoint_sdk"
        } else {
            "entrypoint_cli"
        };
        let id = sqlx::query_scalar!(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
             VALUES ($1, $2, now(), now(), $3, $4) RETURNING id",
            session_uuid, self.project, kind, rule,
        ).fetch_one(self.persist.pool()).await?;
        seed_session_turns(
            self.persist.pool(),
            &session_uuid.to_string(),
            self.project,
            1,
        )
        .await?;

        Ok((id, session_uuid))
    }
}
async fn executor(persist: &PersistHandle) -> anyhow::Result<Executor> {
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    boot(persist, machine).await
}

async fn boot(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<Executor> {
    let boot_id = persist
        .insert_boot(&BootRow {
            machine_uuid: machine,
            instance_id: Uuid::new_v4().to_string(),
            boot_generation: Uuid::new_v4(),
            build_version: "test".to_owned(),
            build_sha: "scoped-work-test".to_owned(),
            build_committed_at: None,
            migration_version: None,
            db_tier: "shared",
            open_links: serde_json::json!([]),
            boot_load_ms: 0,
        })
        .await?;
    Ok(Executor { machine, boot_id })
}

impl Fixture {
    async fn enqueue(&self, sid: i64, source: i64) -> anyhow::Result<()> {
        sqlx::query!(
            "SELECT state.queue_session_input($1,'probe','event',$2,NULL,NULL,now())",
            sid,
            source
        )
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    async fn take(&self) -> anyhow::Result<Input> {
        self.persist
            .eval()
            .claim_input("probe", self.executor, Selection::default())
            .await?
            .ok_or_else(|| anyhow::anyhow!("missing input"))
    }
}

#[tokio::test]
async fn blocked_subject_does_not_starve_peers_or_drop_later_inputs() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (a, _) = fx.session("interactive").await?;
    let (b, _) = fx.session("interactive").await?;
    let (c, _) = fx.session("interactive").await?;
    fx.enqueue(a, 1).await?;
    fx.enqueue(a, 2).await?;
    fx.enqueue(b, 3).await?;
    fx.enqueue(c, 4).await?;
    let held = fx.take().await?;
    assert_eq!(held.claim.session_id(), a);
    let (release, wait) = tokio::sync::oneshot::channel();
    let db = &fx.persist;
    let slow = execution::scoped(db, &held, async {
        assert!(wait.await.is_ok());
        execution::refused(
            &LlmError::SessionCapReached {
                session_id: a,
                calls: 10,
                cap: 10,
            },
            Provider::OpenRouter,
            LlmRole::SessionJudge,
        )
        .await;
        Completion::Empty
    });
    let peers = async {
        for sid in [b, c] {
            let peer = fx.take().await?;
            assert_eq!(peer.claim.session_id(), sid);
            assert!(
                peer.finish(db, Completion::Accepted("mock", peer.source_id))
                    .await?
            );
            assert!(
                !peer
                    .finish(db, Completion::Accepted("duplicate", peer.source_id))
                    .await?
            );
        }
        assert!(release.send(()).is_ok());
        Ok::<_, anyhow::Error>(())
    };
    let (result, processed) = tokio::join!(slow, peers);
    processed?;
    assert!(matches!(result, Completion::Wait("session_cap", _)));
    assert!(held.finish(db, result).await?);
    assert!(
        db.eval()
            .claim_input("probe", fx.executor, Selection::default())
            .await?
            .is_none()
    );
    sqlx::query!(
        "UPDATE state.session_resource_pause SET until_at=now() WHERE resource=$1",
        format!("session/{a}")
    )
    .execute(db.pool())
    .await?;
    let restarted = executor(db).await?;
    let take = || async {
        db.eval()
            .claim_input("probe", restarted, Selection::default())
            .await
    };
    assert!(take().await?.is_none(), "deferred predecessor was bypassed");
    fx.enqueue(b, 5).await?;
    let peer = fx.take().await?;
    assert_eq!(peer.claim.session_id(), b);
    assert!(peer.finish(db, Completion::Empty).await?);
    recovery::make_due(db, &held).await?;
    let retry = take()
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing retry"))?;
    assert_eq!(retry.item, held.item);
    assert!(retry.finish(db, Completion::Empty).await?);
    let state=sqlx::query!("SELECT status,processed_generation,pending_generation,attempts FROM state.session_work WHERE id=$1",held.claim.id)
        .fetch_one(db.pool()).await?;
    assert_eq!(state.status, "pending");
    assert!(state.processed_generation < state.pending_generation);
    assert_eq!(state.attempts, 0);
    let other = fx.take().await?;
    assert_eq!(other.source_id, 2);
    assert!(other.finish(db, Completion::Empty).await?);
    assert!(
        db.eval()
            .claim_input("probe", fx.executor, Selection::default())
            .await?
            .is_none()
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn rollback_supersession_and_expiry_fence_the_writer() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (sid, _) = fx.session("interactive").await?;
    let db = &fx.persist;
    let mut tx = db.pool().begin().await?;
    sqlx::query!(
        "SELECT state.queue_session_input($1,'probe','event',1,NULL,NULL,now())",
        sid
    )
    .execute(&mut *tx)
    .await?;
    tx.rollback().await?;
    assert!(
        db.eval()
            .claim_input("probe", fx.executor, Selection::default())
            .await?
            .is_none()
    );
    fx.enqueue(sid, 1).await?;
    let first = fx.take().await?;
    fx.enqueue(sid, 1).await?;
    assert!(!first.finish(db, Completion::Accepted("stale", 10)).await?);
    let next = fx.take().await?;
    assert_eq!(first.item, next.item);
    assert!(next.revision > first.revision);
    let mut tx = db.pool().begin().await?;
    next.lock(&mut tx).await?;
    next.complete_on(&mut tx, Completion::Accepted("rollback", 11))
        .await?;
    tx.rollback().await?;
    sqlx::query!(
        "UPDATE state.session_work SET claim_expires_at=now()-interval '1 second' WHERE id=$1",
        next.claim.id
    )
    .execute(db.pool())
    .await?;
    assert!(!next.finish(db, Completion::Empty).await?);
    db.recover_session_work("probe").await?;
    sqlx::query!(
        "UPDATE state.session_work SET due_at=now() WHERE id=$1",
        next.claim.id
    )
    .execute(db.pool())
    .await?;
    let recovered = fx.take().await?;
    assert!(recovered.claim.fence > next.claim.fence);
    assert!(
        recovered
            .finish(db, Completion::Accepted("stored", 12))
            .await?
    );
    assert!(!next.finish(db, Completion::Accepted("late", 13)).await?);
    let receipt = sqlx::query!(
        "SELECT result_id,fence,boot_id FROM state.session_inputs WHERE id=$1",
        first.item
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!(receipt.result_id, Some(12));
    assert_eq!(receipt.fence, Some(recovered.claim.fence));
    assert_eq!(receipt.boot_id, Some(fx.executor.boot_id));
    fx.db.cleanup().await
}

#[tokio::test]
async fn role_and_provider_limits_do_not_block_other_resources() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (sid, _) = fx.session("interactive").await?;
    fx.enqueue(sid, 1).await?;
    let input = fx.take().await?;
    let db = &fx.persist;
    let paused = execution::scoped(db, &input, async {
        execution::refused(
            &LlmError::SpendCeilingExceeded {
                spent_usd: 2.0,
                share_usd: 1.0,
                ceiling_usd: 1.0,
            },
            Provider::OpenRouter,
            LlmRole::SessionJudge,
        )
        .await;
        assert!(
            execution::check_resource(Provider::OpenRouter, LlmRole::SessionJudge)
                .await
                .is_err()
        );
        assert!(
            execution::check_resource(Provider::OpenRouter, LlmRole::Steerer)
                .await
                .is_ok()
        );
        execution::refused(
            &LlmError::RateLimited { limit: 5 },
            Provider::OpenRouter,
            LlmRole::Steerer,
        )
        .await;
        assert!(
            execution::check_resource(Provider::OpenRouter, LlmRole::Steerer)
                .await
                .is_err()
        );
        assert!(
            execution::check_resource(Provider::Codex, LlmRole::Steerer)
                .await
                .is_ok()
        );
        Completion::Empty
    })
    .await;
    assert!(matches!(paused, Completion::Wait("resource_refused", _)));
    assert!(input.finish(db, paused).await?);
    fx.db.cleanup().await
}

#[tokio::test]
async fn steering_priority_survives_peer_claims_and_new_generations() -> anyhow::Result<()> {
    use crate::store::persistence::scoped_work::inputs::Step;
    let fx = Fixture::new().await?;
    let (sid, _) = fx.session("interactive").await?;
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
    for (instance, precedence) in [("second", 1), ("first", 0)] {
        job.enqueue(
            &mut tx,
            "fleet_steerer",
            &Step {
                instance,
                precedence,
                event: "response",
                source_id: request,
                deadline: chrono::Utc::now() - chrono::Duration::minutes(1),
            },
        )
        .await?;
    }
    job.complete_on(&mut tx, Completion::Empty).await?;
    tx.commit().await?;
    let take = || async {
        db.eval()
            .claim_input("fleet_steerer", fx.executor, Selection::default())
            .await
    };
    let first = take()
        .await?
        .ok_or_else(|| anyhow::anyhow!("first steerer"))?;
    assert_eq!(first.claim.key.actor.instance, "first");
    assert!(take().await?.is_none());
    assert!(
        first
            .finish(db, Completion::Accepted("evaluated", first.item))
            .await?
    );
    let second = take()
        .await?
        .ok_or_else(|| anyhow::anyhow!("remaining steerer"))?;
    assert_eq!(second.claim.key.actor.instance, "second");
    assert!(second.finish(db, Completion::Empty).await?);
    assert!(take().await?.is_none());
    fx.db.cleanup().await
}

async fn set_ended(db: &PersistHandle, turn: i64, ended: bool) -> anyhow::Result<()> {
    let changed = sqlx::query!(
        "UPDATE sessions.sessions SET ended_at=CASE WHEN $2::bool THEN now() END,
            ended_reason=CASE WHEN $2 THEN 'released' END
          WHERE id=(SELECT session_id FROM memory.operator_turns WHERE id=$1)",
        turn,
        ended
    )
    .execute(db.pool())
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    Ok(())
}

async fn next_facts(db: &PersistHandle, owner: Executor) -> anyhow::Result<Option<Input>> {
    for _ in 0..10 {
        let Some(job) = db
            .eval()
            .claim_input("turn_judge", owner, Selection::default())
            .await?
        else {
            return Ok(None);
        };
        if job.event == "facts" {
            return Ok(Some(job));
        }
        assert!(job.finish(db, Completion::Empty).await?);
    }
    anyhow::bail!("facts did not advance")
}

#[tokio::test]
async fn peer_projects_while_first_model_is_held() -> anyhow::Result<()> {
    use crate::judge_worker::{
        live_judge::process_input, live_shared::LiveJudgeShared, ownership_test_model::TestModel,
        ownership_test_support,
    };
    use crate::llm::{OpenRouterClient, limiter::CallLimiter};
    use std::sync::Arc;
    let Some(f) = ownership_test_support::Fixture::new(1).await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required")
    };
    let owner = executor(&f.persist).await?;
    set_ended(&f.persist, f.turns[0], false).await?;
    assert!(next_facts(&f.persist, owner).await?.is_none());
    set_ended(&f.persist, f.turns[0], true).await?;
    ownership_test_support::seed_turns(&f.persist, 1).await?;
    let first = next_facts(&f.persist, owner)
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing first facts"))?;
    let second = next_facts(&f.peer, owner)
        .await?
        .ok_or_else(|| anyhow::anyhow!("missing peer facts"))?;
    assert_ne!(first.claim.session_id(), second.claim.session_id());
    let peer = TestModel::start().await?;
    let window = Duration::from_secs(60);
    let llm = OpenRouterClient::new_with_limiter(
        "sk-test".to_owned(),
        "test-model".to_owned(),
        Some(peer.url()),
        Some(Duration::from_secs(10)),
        Arc::new(CallLimiter::new(100, window, 100, window)),
    )?
    .with_role(LlmRole::JudgeWorker);
    let shared = LiveJudgeShared::default();
    let judge = f.judge(&f.persist, &shared);
    let mut other = f.judge(&f.peer, &shared);
    other.llm = &llm;
    let slow = execution::scoped(&f.persist, &first, async {
        process_input(&judge, first.source_id)
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error,"test model failed");
                Completion::Failure("judge_failed")
            })
    });
    let fast = async {
        f.model.entered().await?;
        peer.release();
        let done = execution::scoped(&f.peer, &second, async {
            process_input(&other, second.source_id)
                .await
                .unwrap_or_else(|error| {
                    tracing::error!(%error,"test model failed");
                    Completion::Failure("judge_failed")
                })
        })
        .await;
        assert!(matches!(done, Completion::Accepted("verdict", _)));
        assert_eq!(f.verdict_count().await?, 1);
        assert!(!second.finish(&f.peer, Completion::Empty).await?);
        f.model.release();
        anyhow::Ok(())
    };
    let (done, fast) =
        tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(slow, fast) }).await?;
    fast?;
    assert!(matches!(done, Completion::Accepted("verdict", _)));
    assert_eq!((f.model.calls(), peer.calls()), (1, 1));
    assert_eq!(f.verdict_count().await?, 2);
    peer.stop().await?;
    f.cleanup().await
}
