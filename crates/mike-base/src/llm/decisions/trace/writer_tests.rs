use serde_json::json;
use uuid::Uuid;

use super::fixtures::{asks, stage, yes};
use super::{ItemEffect, passed_over, settled, waiting};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;

#[tokio::test]
async fn an_effect_on_a_question_nobody_asked_is_counted_as_lost() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.9) })).await;
    let decider = stage.decider("capture_lost");
    let state = json!({ "task": Uuid::new_v4().to_string() });
    let asked = decider
        .ask(
            "capture_v1",
            state,
            asks(&["q"]),
            DecisionSubject::default(),
            json!({}),
        )
        .await;
    let effects = ["q", "other"].map(|key| ItemEffect::new(key, "test", "sent"));
    decider
        .mark_items(&asked, json!({}), "sent", &effects)
        .await;
    passed_over(&stage.persist, "Not A Point", "refused", 1);
    settled(&stage.persist).await;
    let gaps: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT point, what, why, lost FROM decisions.capture_gaps
          WHERE point IN ('capture_lost', 'Not A Point') ORDER BY what",
    )
    .fetch_all(stage.persist.pool())
    .await?;
    let named =
        |point: &str, what: &str, why: &str| (point.to_owned(), what.to_owned(), why.to_owned(), 1);
    assert_eq!(
        gaps,
        [
            named(
                "capture_lost",
                "effect",
                "the decision asked no such question"
            ),
            named(
                "Not A Point",
                "passed_over",
                "the database refused it: passed_over_point_check"
            ),
        ]
    );
    Ok(())
}

#[test]
fn work_given_outside_the_runtime_waits_for_the_next_one_inside_it() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let Some(stage) = runtime.block_on(stage())? else {
        return Ok(());
    };
    passed_over(&stage.persist, "capture_outside", "rule", 1);
    assert_eq!(waiting(&stage.persist), 1);
    let times: i64 = runtime.block_on(async {
        passed_over(&stage.persist, "capture_outside", "rule", 2);
        settled(&stage.persist).await;
        sqlx::query_scalar(
            "SELECT times FROM decisions.passed_over WHERE point = 'capture_outside'",
        )
        .fetch_one(stage.persist.pool())
        .await
    })?;
    assert_eq!((waiting(&stage.persist), times), (0, 3));
    Ok(())
}

#[tokio::test]
async fn a_point_that_is_off_counts_who_wanted_it_and_writes_the_counts_together()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let mut overlay = crate::settings::SettingsOverlay::default();
    overlay
        .decisions_point_modes
        .insert("capture_off".to_owned(), "off".to_owned());
    for toggle_on in [true, true, true, false] {
        assert!(Decider::for_point(&stage.persist, toggle_on, &overlay, "capture_off").is_none());
    }
    settled(&stage.persist).await;
    let counted: Vec<(String, i64)> = sqlx::query_as(
        "SELECT reason, times FROM decisions.passed_over WHERE point = 'capture_off' ORDER BY reason",
    )
    .fetch_all(stage.persist.pool())
    .await?;
    assert_eq!(
        counted,
        [("layer_off".to_owned(), 1), ("point_off".to_owned(), 3)]
    );
    Ok(())
}
