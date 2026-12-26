use chrono::{Duration, Utc};
use serde_json::json;

use super::tests::{FakeJudge, answer};
use super::{JudgeError, jev, judge_batch};
use crate::llm::decisions::point::Decider;
use crate::llm::{LlmError, OpenRouterClient};
use crate::reminders::supply_floor::rows_tests::stub;
use crate::settings::SettingsOverlay;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

#[tokio::test]
async fn fallback_refused_for_one_session_at_its_cap_is_still_asked_about_the_next_item()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let supplied = [
        lesson(f.lessons[0], "proxy", None),
        lesson(f.lessons[1], "proxy", None),
    ];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    let unreadable = stub(200, json!({})).await;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(unreadable.uri()),
        None,
    )?;
    let overlay = SettingsOverlay::default();
    let decider = Decider::for_point(&client, &f.handle, true, &overlay, jev::POINT)
        .ok_or_else(|| anyhow::anyhow!("no supply decider"))?;
    let at_cap = JudgeError::from(LlmError::SessionCapReached {
        session_id: 1,
        calls: 500,
        cap: 500,
    });
    let fallback = FakeJudge::new(vec![answer("used"), Err(at_cap)]);
    let judge = jev::JevJudge::new(&fallback, decider);

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.failed, pass.rate_limited), (1, 0, true));
    f._db.cleanup().await
}

#[tokio::test]
async fn items_wait_while_our_model_cannot_be_reached_and_no_other_model_is_asked()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let supplied = [lesson(f.lessons[0], "proxy", None)];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    let client = OpenRouterClient::new(String::new(), "typesafe/jev-1.14".to_owned(), None, None)?;
    let nobody_listens_on = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let overlay = SettingsOverlay {
        decisions_jev_points: "none".to_owned(),
        decisions_local_url: format!("http://{nobody_listens_on}"),
        ..SettingsOverlay::default()
    };
    let decider = Decider::for_point(&client, &f.handle, true, &overlay, jev::POINT)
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
