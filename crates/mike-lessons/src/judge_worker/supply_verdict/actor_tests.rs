use std::sync::Mutex;

use chrono::{Duration, Utc};

use super::prompt::Answer;
use super::{JudgeError, SupplyJudge, judge_batch};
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

#[tokio::test]
async fn supply_verdict_skips_items_of_session_quiet_past_window() -> anyhow::Result<()> {
    calls::clear();
    let f = Fixture::boot().await?;
    let lessons = [SuppliedLesson {
        lesson_id: f.lessons[0],
        route: "mod",
        score: Some(0.9),
        choice: None,
    }];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    sqlx::query(
        "UPDATE sessions.sessions SET last_seen = now() - interval '2 days',
                last_heartbeat_at = NULL
          WHERE session_uuid = $1",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    let judge = CountingJudge::default();

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.failed), (0, 0));
    let asked = *judge
        .asked
        .lock()
        .map_err(|_| anyhow::anyhow!("poisoned"))?;
    assert_eq!(
        asked, 0,
        "nothing is asked about a session quiet past the window"
    );
    Ok(())
}
