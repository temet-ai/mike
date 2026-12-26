use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{Duration, SubsecRound, Utc};

use super::{JudgeError, Judgment, Purpose, SupplyJudge, judge_batch};
use crate::lesson_cache::assignment::SentBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{
    JudgmentInput, JudgmentMemo, NewVerdict, PendingSessions, PendingVerdict, SuppliedLesson,
};

struct Counting {
    calls: AtomicUsize,
    outcome: Result<Judgment, JudgeError>,
    rubric: &'static str,
}

impl SupplyJudge for Counting {
    fn model(&self) -> &str {
        "retry-test"
    }

    fn rubric(&self) -> String {
        self.rubric.to_owned()
    }

    async fn judge(
        &self,
        _item: &PendingVerdict,
        _user: &str,
        _purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.outcome.clone()
    }
}

fn unsure() -> Counting {
    Counting {
        calls: AtomicUsize::new(0),
        outcome: Ok(Judgment::Unsure),
        rubric: "retry-test-v1",
    }
}

pub(super) async fn supplied(f: &Fixture) -> anyhow::Result<()> {
    f.handle
        .lessons()
        .record_supplied_lessons(
            f.requests[0],
            f.session,
            &[SuppliedLesson {
                lesson_id: f.lessons[0],
                route: "proxy",
                score: None,
                choice: None,
                supplies: None,
                sent_by: SentBy::NoDecision,
                as_sent: None,
            }],
            Default::default(),
        )
        .await?;
    Ok(())
}

#[tokio::test]
async fn unsure_identical_inputs_after_restart_waits_for_new_evidence() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let now = Utc::now() + Duration::hours(1);
    let judge = unsure();
    assert_eq!(judge_batch(&f.handle, &judge, now).await.unresolved, 1);
    let reopened = f._db.persist().await?;
    for offset in [10, 20, 30] {
        assert_eq!(
            judge_batch(&reopened, &judge, now + Duration::minutes(offset))
                .await
                .unresolved,
            0
        );
    }
    assert_eq!(judge.calls.load(Ordering::SeqCst), 1);
    sqlx::query("UPDATE memory.turn_facts SET built_at = built_at + interval '1 second' WHERE session_id = (SELECT id FROM sessions.sessions WHERE session_uuid = $1)")
        .bind(f.session).execute(f.handle.pool()).await?;
    assert_eq!(
        judge_batch(&reopened, &judge, now + Duration::minutes(35))
            .await
            .unresolved,
        0
    );
    assert_eq!(judge.calls.load(Ordering::SeqCst), 1);
    sqlx::query(
        "UPDATE memory.operator_turns SET reaction = 'corrected', user_prompt = 'And the other one'
          WHERE start_request_id = $1",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    assert_eq!(
        judge_batch(&reopened, &judge, now + Duration::minutes(40))
            .await
            .unresolved,
        1
    );
    assert_eq!(judge.calls.load(Ordering::SeqCst), 2);
    let rows = reopened
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    assert_eq!(rows[0].judge_outcome.as_deref(), Some("unsure"));
    assert_eq!(rows[0].judge_failures, 0);
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn unsure_changed_rubric_reconsiders_once() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let now = Utc::now() + Duration::hours(1);
    let old = unsure();
    assert_eq!(judge_batch(&f.handle, &old, now).await.unresolved, 1);
    let new = Counting {
        rubric: "retry-test-v2",
        ..unsure()
    };
    assert_eq!(judge_batch(&f.handle, &new, now).await.unresolved, 1);
    assert_eq!(judge_batch(&f.handle, &new, now).await.unresolved, 0);
    assert_eq!(new.calls.load(Ordering::SeqCst), 1);
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn judge_batch_failed_item_backs_off_and_exposes_failure() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let now = Utc::now().trunc_subsecs(6) + Duration::hours(1);
    let judge = Counting {
        outcome: Err(JudgeError::Failed("bad json".to_owned())),
        ..unsure()
    };
    assert_eq!(judge_batch(&f.handle, &judge, now).await.failed, 1);
    assert_eq!(
        judge_batch(&f.handle, &judge, now + Duration::minutes(10))
            .await
            .failed,
        0
    );
    assert_eq!(
        judge_batch(&f.handle, &judge, now + Duration::minutes(30))
            .await
            .failed,
        1
    );
    assert_eq!(
        judge_batch(&f.handle, &judge, now + Duration::minutes(89))
            .await
            .failed,
        0
    );
    let rows = f
        .handle
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    assert_eq!(rows[0].judge_failures, 2);
    assert_eq!(rows[0].last_judge_error.as_deref(), Some("bad json"));
    let retry = rows[0]
        .judge_retry_after
        .ok_or_else(|| anyhow::anyhow!("no retry time"))?;
    assert!(
        (retry - (now + Duration::minutes(90)))
            .num_milliseconds()
            .abs()
            <= 1
    );
    let figures = f
        .handle
        .lessons()
        .supply_figures(now - Duration::days(1))
        .await?;
    assert_eq!(figures.iter().map(|r| r.failing).sum::<i64>(), 1);
    f._db.cleanup().await?;
    Ok(())
}

#[test]
fn failed_eighth_attempt_is_held_until_lookback_end() {
    let now = Utc::now();
    let end = now + Duration::days(14);
    let mut memo = JudgmentMemo::default();
    for (attempt, minutes) in [30, 60, 120, 240, 480, 960, 1440].into_iter().enumerate() {
        memo.failed("error".to_owned(), now, end);
        assert_eq!(memo.failures, u32::try_from(attempt).unwrap_or(0) + 1);
        assert_eq!(memo.until, Some(now + Duration::minutes(minutes)));
    }
    memo.failed("error".to_owned(), now, end);
    assert_eq!(memo.failures, 8);
    assert_eq!(memo.until, Some(end));
}

pub(super) async fn pending(f: &Fixture) -> anyhow::Result<PendingVerdict> {
    let now = Utc::now() + Duration::hours(1);
    f.handle
        .lessons()
        .supplied_items_pending_verdict(
            1,
            now - Duration::days(14),
            now,
            &PendingSessions::of(crate::session_state::actors::EVERY_KIND),
        )
        .await?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("no pending item"))
}

pub(super) fn input() -> JudgmentInput {
    JudgmentInput {
        fingerprint: "input".to_owned(),
        rubric: "v1".to_owned(),
        purpose: "live",
    }
}

#[tokio::test]
async fn concurrent_claimants_make_one_call_and_stale_completion_cannot_overwrite()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let item = pending(&f).await?;
    let now = Utc::now();
    let lessons = f.handle.lessons();
    let (first, second) = tokio::join!(
        lessons.claim_supply_judgment(&item, input(), now),
        lessons.claim_supply_judgment(&item, input(), now),
    );
    let (first, second) = (first?, second?);
    assert_ne!(first.is_some(), second.is_some());
    let claim = first
        .or(second)
        .ok_or_else(|| anyhow::anyhow!("no claimant"))?;
    sqlx::query("UPDATE state.session_memos SET value = jsonb_set(value, '{claim}', to_jsonb($2::text)) WHERE session_uuid = $1 AND kind = 'verdict_deferred'")
        .bind(f.session).bind(uuid::Uuid::new_v4().to_string()).execute(f.handle.pool()).await?;
    let mut memo = claim.memo.clone();
    memo.settled("settled");
    let verdict = NewVerdict {
        item_id: item.item_id,
        verdict: "used",
        rationale: "",
        evidence: "",
        model: "test",
        input_text: "",
        question_set: Some("v1"),
    };
    assert!(
        !lessons
            .finish_supply_judgment(&claim, &memo, Some(&verdict))
            .await?
    );
    let rows = lessons.supplied_items_for_session(f.session, 10, 0).await?;
    assert!(rows[0].verdict.is_none());
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn changed_evidence_during_call_retains_pending_work() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let item = pending(&f).await?;
    let now = Utc::now();
    let lessons = f.handle.lessons();
    let claim = lessons
        .claim_supply_judgment(&item, input(), now)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no claim"))?;
    sqlx::query(
        "UPDATE memory.operator_turns SET reaction = 'corrected', user_prompt = 'And the other one'
          WHERE start_request_id = $1",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    let mut memo = claim.memo.clone();
    memo.settled("unsure");
    assert!(!lessons.finish_supply_judgment(&claim, &memo, None).await?);
    let fresh = pending(&f).await?;
    let changed = JudgmentInput {
        fingerprint: "changed".to_owned(),
        ..input()
    };
    assert!(
        lessons
            .claim_supply_judgment(&fresh, changed, now)
            .await?
            .is_some()
    );
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn unsure_full_batch_does_not_hide_later_eligible_items() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let ids: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
         SELECT l.project_id, l.kind_id, 'independent lesson ' || g::text, l.stage_id
         FROM memory.lessons l CROSS JOIN generate_series(1, 27) g WHERE l.id = $1 RETURNING id",
    )
    .bind(f.lessons[0])
    .fetch_all(f.handle.pool())
    .await?;
    let lessons: Vec<_> = ids
        .into_iter()
        .map(|lesson_id| SuppliedLesson {
            lesson_id,
            route: "proxy",
            score: None,
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
        })
        .collect();
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    let judge = unsure();
    let now = Utc::now() + Duration::hours(1);
    assert_eq!(judge_batch(&f.handle, &judge, now).await.unresolved, 25);
    assert_eq!(judge_batch(&f.handle, &judge, now).await.unresolved, 2);
    assert_eq!(judge_batch(&f.handle, &judge, now).await.unresolved, 0);
    assert_eq!(judge.calls.load(Ordering::SeqCst), 27);
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn rate_refusal_preserves_failure_count_and_waits_two_hours() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let now = Utc::now().trunc_subsecs(6) + Duration::hours(1);
    let failed = Counting {
        outcome: Err(JudgeError::Failed("bad json".to_owned())),
        ..unsure()
    };
    assert_eq!(judge_batch(&f.handle, &failed, now).await.failed, 1);
    let refused = Counting {
        outcome: Err(JudgeError::RateLimited("quota".to_owned())),
        ..unsure()
    };
    assert!(
        judge_batch(&f.handle, &refused, now + Duration::minutes(30))
            .await
            .rate_limited
    );
    let rows = f
        .handle
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    assert_eq!(rows[0].judge_failures, 1);
    assert_eq!(rows[0].last_judge_error.as_deref(), Some("bad json"));
    assert_eq!(rows[0].judge_outcome.as_deref(), Some("rate_limited"));
    let retry = rows[0]
        .judge_retry_after
        .ok_or_else(|| anyhow::anyhow!("no retry time"))?;
    assert!(
        (retry - (now + Duration::minutes(150)))
            .num_milliseconds()
            .abs()
            <= 1
    );
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn abandoned_claim_counts_unknown_completion_and_delays_retry() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supplied(&f).await?;
    let item = pending(&f).await?;
    let now = Utc::now();
    let lessons = f.handle.lessons();
    let first = lessons
        .claim_supply_judgment(&item, input(), now)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no initial claim"))?;
    assert!(
        lessons
            .claim_supply_judgment(&item, input(), now + Duration::minutes(31))
            .await?
            .is_none()
    );
    let next = lessons
        .claim_supply_judgment(&item, input(), now + Duration::minutes(62))
        .await?
        .ok_or_else(|| anyhow::anyhow!("retry not admitted"))?;
    assert_eq!(next.memo.failures, 1);
    assert_ne!(first.token, next.token);
    assert!(
        !lessons
            .finish_supply_judgment(&first, &first.memo, None)
            .await?
    );
    let mut outcome = next.memo.clone();
    outcome.settled("unsure");
    assert!(
        lessons
            .finish_supply_judgment(&next, &outcome, None)
            .await?
    );
    f._db.cleanup().await?;
    Ok(())
}
