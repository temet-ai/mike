use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::Utc;

use super::retry_tests::{input, pending, supplied};
use super::{JudgeError, Judgment, Purpose, SupplyJudge, judge_batch};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::pool_classes::PoolClasses;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{NewVerdict, PendingVerdict};

struct Label(AtomicUsize);

impl SupplyJudge for Label {
    fn model(&self) -> &str {
        "completion-test"
    }

    async fn judge(&self, _: &PendingVerdict, _: &str, _: Purpose) -> Result<Judgment, JudgeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Judgment::Label(super::prompt::Answer {
            verdict: "used".to_owned(),
            rationale: "evidence supports use".to_owned(),
            evidence: String::new(),
        }))
    }
}

#[tokio::test]
async fn settled_verdict_new_evidence_is_reconsidered_once() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let now = Utc::now() + chrono::Duration::hours(1);
    let judge = Label(AtomicUsize::new(0));
    assert_eq!(judge_batch(&f.handle, &judge, now).await.judged, 1);
    assert_eq!(judge_batch(&f.handle, &judge, now).await.judged, 0);
    sqlx::query(
        "UPDATE memory.operator_turns SET reaction = 'corrected', user_prompt = 'And the other one'
          WHERE start_request_id = $1",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    assert_eq!(judge_batch(&f.handle, &judge, now).await.judged, 1);
    assert_eq!(judge_batch(&f.handle, &judge, now).await.judged, 0);
    assert_eq!(judge.0.load(Ordering::SeqCst), 2);
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn completion_waiting_for_source_writer_reads_committed_revision() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let item = pending(&f).await?;
    let claim = f
        .handle
        .lessons()
        .claim_supply_judgment(&item, input(), Utc::now())
        .await?
        .ok_or_else(|| anyhow::anyhow!("no claim"))?;
    let mut writer = f.handle.pool().begin().await?;
    sqlx::query("UPDATE memory.turn_facts SET built_at = built_at + interval '1 second' WHERE operator_turn_id = $1")
        .bind(item.turn_id).execute(&mut *writer).await?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&f._db.database_url)
        .await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&pool)
        .await?;
    let completion = PersistHandle::from_pools(PoolClasses::single(pool));
    let item_id = item.item_id;
    let task = tokio::spawn(async move {
        let verdict = NewVerdict {
            item_id,
            verdict: "used",
            rationale: "old",
            evidence: "",
            model: "test",
            input_text: "input",
            question_set: Some("v1"),
        };
        let mut memo = claim.memo.clone();
        memo.settled("settled");
        completion
            .lessons()
            .finish_supply_judgment(&claim, &memo, Some(&verdict))
            .await
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE pid = $1 AND wait_event_type = 'Lock')",
            ).bind(pid).fetch_one(f.handle.pool()).await?;
            if waiting { break; }
            tokio::task::yield_now().await;
        }
        anyhow::Ok(())
    }).await??;
    writer.commit().await?;
    assert!(!task.await??);
    let rows = f
        .handle
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    assert!(rows[0].verdict.is_none());
    assert_eq!(rows[0].judge_outcome.as_deref(), Some("superseded"));
    let fresh = pending(&f).await?;
    let retry = f
        .handle
        .lessons()
        .claim_supply_judgment(&fresh, input(), Utc::now())
        .await?
        .ok_or_else(|| anyhow::anyhow!("new revision not admitted"))?;
    assert!(
        retry.replay.is_some(),
        "the identical input reuses the completed answer"
    );
    f._db.cleanup().await?;
    Ok(())
}
