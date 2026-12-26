use std::sync::Mutex;

use chrono::{Duration, Utc};

use super::prompt::Answer;
use super::{JudgeError, SupplyJudge, judge_batch};
use crate::lesson_cache::assignment::SentBy;
use crate::session_state::actors::calls;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{PendingVerdict, SuppliedLesson};

#[derive(Default)]
struct CountingJudge {
    asked: Mutex<usize>,
}

impl SupplyJudge for CountingJudge {
    fn model(&self) -> &str {
        "counting-judge"
    }

    async fn judge(
        &self,
        _item: &PendingVerdict,
        _user: &str,
        _purpose: super::Purpose,
    ) -> Result<super::Judgment, JudgeError> {
        *self
            .asked
            .lock()
            .map_err(|_| JudgeError::Failed("poisoned".to_owned()))? += 1;
        Ok(super::Judgment::Label(Answer {
            verdict: "used".to_owned(),
            rationale: "judged".to_owned(),
            evidence: String::new(),
        }))
    }
}

pub(super) async fn quiet_for_days(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE sessions.sessions SET last_seen = now() - interval '5 days',
                last_heartbeat_at = NULL
          WHERE session_uuid = $1",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn supply_verdict_judges_items_of_session_quiet_for_days() -> anyhow::Result<()> {
    calls::clear();
    let f = Fixture::boot().await?;
    let lessons = [SuppliedLesson {
        lesson_id: f.lessons[0],
        route: "mod",
        score: Some(0.9),
        choice: None,
        supplies: None,
        sent_by: SentBy::NoDecision,
        as_sent: None,
    }];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    quiet_for_days(&f).await?;
    let judge = CountingJudge::default();

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.failed), (1, 0));
    let asked = *judge
        .asked
        .lock()
        .map_err(|_| anyhow::anyhow!("poisoned"))?;
    assert_eq!(asked, 1);
    Ok(())
}
