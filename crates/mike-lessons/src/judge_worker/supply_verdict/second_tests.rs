use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::{CHECKED_PERCENT, Share, drawn};
use crate::judge_worker::supply_verdict::tests::{FakeJudge, answer};
use crate::judge_worker::supply_verdict::{JudgeError, jev, judge_batch};
use crate::reminders::supply_floor::rows_tests::{decider, stub};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

#[test]
fn live_share_draws_a_quarter_of_the_items_and_the_same_ones_each_time() {
    let taken = (1..=20_000)
        .filter(|id| drawn(*id, CHECKED_PERCENT))
        .count();
    let share = taken as f64 / 200.0;
    assert!((share - CHECKED_PERCENT as f64).abs() < 1.5, "{share}");
    assert!((1..=1_000).all(|id| drawn(id, 100) && !drawn(id, 0)));
}

fn jev_says_used() -> Value {
    let noul = |value: f64| json!({"type": "noul", "noul": value});
    json!({
        "model": "typesafe/jev-1.14",
        "answers": {
            "situation_met": noul(0.9),
            "next_message_corrects_memory": noul(0.1),
            "acted_on_memory": noul(0.9),
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

struct Stored {
    verdict: Option<String>,
    model: Option<String>,
    labels: Vec<(String, String)>,
}

async fn judged_with(second: Result<super::Answer, JudgeError>) -> anyhow::Result<Stored> {
    let f = Fixture::boot().await?;
    let supplied = [lesson(f.lessons[0], "tether", None)];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    let server = stub(200, jev_says_used()).await;
    let model = FakeJudge::new(vec![second]);
    let judge = jev::JevJudge::new(&model, decider(&server, &f.handle)?).checking(Share::EVERY);
    judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT verdict, model FROM memory.supplied_item_verdicts")
            .fetch_optional(f.handle.pool())
            .await?;
    let labels = sqlx::query_as(
        "SELECT label, writer FROM decisions.outcomes WHERE label_source = 'sonnet_rejudge'",
    )
    .fetch_all(f.handle.pool())
    .await?;
    f._db.cleanup().await?;
    let (verdict, model) = row.unzip();
    Ok(Stored {
        verdict,
        model,
        labels,
    })
}

#[tokio::test]
async fn a_checked_lesson_keeps_the_second_verdict_and_labels_jevs_answer() -> anyhow::Result<()> {
    let stored = judged_with(answer("ignored")).await?;
    assert_eq!(stored.verdict.as_deref(), Some("ignored"));
    assert_eq!(stored.model.as_deref(), Some("fake-judge"));
    assert_eq!(stored.labels, [("wrong".to_owned(), "claude".to_owned())]);
    Ok(())
}

#[tokio::test]
async fn jevs_verdict_stands_when_the_second_judge_fails() -> anyhow::Result<()> {
    let stored = judged_with(Err(JudgeError::Failed("down".to_owned()))).await?;
    assert_eq!(stored.verdict.as_deref(), Some("used"));
    assert!(
        stored
            .model
            .is_some_and(|model| model.starts_with("typesafe/"))
    );
    assert!(stored.labels.is_empty());
    Ok(())
}
