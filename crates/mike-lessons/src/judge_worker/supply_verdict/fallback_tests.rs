use chrono::{Duration, Utc};

use super::tests::{FakeJudge, answer};
use super::{jev, judge_batch};
use crate::llm::decisions::point::Decider;
use crate::settings::SettingsOverlay;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

#[tokio::test]
async fn items_wait_while_our_model_cannot_be_reached_and_no_other_model_is_asked()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let supplied = [lesson(f.lessons[0], "proxy", None)];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    let nobody_listens_on = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let overlay = SettingsOverlay {
        decisions_local_url: format!("http://{nobody_listens_on}"),
        ..SettingsOverlay::default()
    };
    let decider = Decider::for_point(&f.handle, true, &overlay, jev::POINT)
        .ok_or_else(|| anyhow::anyhow!("no supply decider"))?;
    let fallback = FakeJudge::new(vec![answer("used")]);
    let judge = jev::JevJudge::new(&fallback, decider);

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.failed, pass.rate_limited), (0, 0, true));
    let outcome: String = sqlx::query_scalar(
        "SELECT outcome FROM decisions.records WHERE point = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(jev::POINT)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(outcome, "transport_error");
    f._db.cleanup().await
}

#[tokio::test]
async fn a_lesson_let_through_is_judged_by_the_other_model_and_only_that_verdict_counts()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let supplied = [lesson(f.lessons[0], "proxy", None)];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    sqlx::query("UPDATE memory.supplied_items SET chance = 0.05")
        .execute(f.handle.pool())
        .await?;
    let nobody_listens_on = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let overlay = SettingsOverlay {
        decisions_local_url: format!("http://{nobody_listens_on}"),
        ..SettingsOverlay::default()
    };
    let decider = Decider::for_point(&f.handle, true, &overlay, jev::POINT)
        .ok_or_else(|| anyhow::anyhow!("no supply decider"))?;
    let other = FakeJudge::new(vec![answer("used")]);
    let judge = jev::JevJudge::new(&other, decider);

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.rate_limited), (1, false));
    let ours = holds_judged_by(&f, "local/qwen3-4b-decisions-2").await?;
    assert_eq!(ours, [(1, 0, 0)]);
    assert_eq!(holds_judged_by(&f, "claude/sonnet").await?, [(1, 1, 0)]);
    f._db.cleanup().await
}

async fn holds_judged_by(f: &Fixture, model: &str) -> anyhow::Result<Vec<(i64, i64, i64)>> {
    sqlx::query("UPDATE memory.supplied_item_verdicts SET model = $1")
        .bind(model)
        .execute(f.handle.pool())
        .await?;
    let holds = crate::llm::decisions::store(&f.handle)
        .weekly_lesson_holds(&crate::llm::decisions::weekly::weeks_until(Utc::now()))
        .await?;
    Ok(holds
        .iter()
        .map(|week| (week.let_through, week.judged, week.right))
        .collect())
}
