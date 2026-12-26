use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use super::fixtures::{asks, stage, yes};
use super::{Observation, Seen, observe, settled};
use crate::llm::decisions::record::DecisionSubject;

fn seen(item_key: &str, value: &str) -> Observation {
    let at = Utc::now() - Duration::hours(3);
    Observation {
        point: "lesson_supply".to_owned(),
        axis: "lesson_*".to_owned(),
        item_key: item_key.to_owned(),
        state: Seen::Settled,
        value: Some(value.to_owned()),
        writer: "session",
        source: "capture_test",
        source_version: 1,
        source_key: "tool:1".to_owned(),
        assisted: false,
        partial: false,
        observed_at: at,
        available_at: at,
        detail: json!({}),
        withdrawn: false,
    }
}

type Resolved = (Option<String>, bool, bool);

#[tokio::test]
async fn equal_labels_of_two_items_stay_two_and_the_same_ones_again_add_nothing()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("lesson_supply");
    stage
        .answers(200, json!({ "lesson_1": yes(0.9), "lesson_2": yes(0.9) }))
        .await;
    let turn = i64::from(Uuid::new_v4().as_fields().0) + 1;
    let subject = DecisionSubject {
        operator_turn_id: Some(turn),
        ..DecisionSubject::default()
    };
    decider
        .ask(
            "capture_v1",
            json!({}),
            asks(&["lesson_1", "lesson_2"]),
            subject,
            json!({}),
        )
        .await;
    settled(&stage.persist).await;
    let keys = [1, 2].map(|lesson| format!("turn:{turn}/lesson:{lesson}"));
    let both = keys.clone().map(|key| seen(&key, "true"));
    assert_eq!(observe(&stage.persist, &both).await?, 2);
    assert_eq!(observe(&stage.persist, &both).await?, 0);
    let resolved: Vec<Resolved> = sqlx::query_as(
        "SELECT value, conflicting, item_id IS NOT NULL
           FROM decisions.resolved_evidence WHERE item_key = ANY($1)",
    )
    .bind(keys.to_vec())
    .fetch_all(stage.persist.pool())
    .await?;
    assert_eq!(resolved, vec![(Some("true".to_owned()), false, true); 2]);
    Ok(())
}

#[tokio::test]
async fn evidence_that_changes_is_known_from_now_and_conflicts_settle_nothing() -> anyhow::Result<()>
{
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let pool = stage.persist.pool();
    let key = format!("test:{}", Uuid::new_v4());
    let started = Utc::now();
    let resolved = || async {
        sqlx::query_as::<_, (Option<String>, bool, bool)>(
            "SELECT value, conflicting, available_at >= $2
               FROM decisions.resolved_evidence WHERE item_key = $1",
        )
        .bind(&key)
        .bind(started)
        .fetch_optional(pool)
        .await
    };
    let first = seen(&key, "true");
    observe(&stage.persist, std::slice::from_ref(&first)).await?;
    assert_eq!(
        resolved().await?,
        Some((Some("true".to_owned()), false, false))
    );

    let known_later = Observation {
        available_at: first.available_at + Duration::hours(1),
        ..first.clone()
    };
    assert_eq!(
        observe(&stage.persist, std::slice::from_ref(&known_later)).await?,
        1
    );
    assert_eq!(
        observe(&stage.persist, std::slice::from_ref(&known_later)).await?,
        0
    );
    assert_eq!(
        resolved().await?,
        Some((Some("true".to_owned()), false, true))
    );

    let against = Observation {
        source_key: "tool:2".to_owned(),
        ..seen(&key, "false")
    };
    observe(&stage.persist, std::slice::from_ref(&against)).await?;
    assert!(matches!(resolved().await?, Some((None, true, _))));

    let operator = Observation {
        writer: "operator",
        source_key: "turn:9".to_owned(),
        ..seen(&key, "false")
    };
    observe(&stage.persist, std::slice::from_ref(&operator)).await?;
    assert!(matches!(resolved().await?, Some((Some(value), false, _)) if value == "false"));

    let taken_back = [known_later, against, operator].map(|row| Observation {
        withdrawn: true,
        ..row
    });
    assert_eq!(observe(&stage.persist, &taken_back).await?, 3);
    assert_eq!(resolved().await?, None);

    let model = Observation {
        writer: "our_model",
        source_key: "verdict:1".to_owned(),
        ..seen(&key, "true")
    };
    let assisted = Observation {
        writer: "operator",
        assisted: true,
        source_key: "click:1".to_owned(),
        ..seen(&key, "true")
    };
    let looked = Observation {
        state: Seen::Unknown,
        value: None,
        source_key: "tool:3".to_owned(),
        ..seen(&key, "")
    };
    assert_eq!(
        observe(&stage.persist, &[model, assisted, looked]).await?,
        3
    );
    assert_eq!(resolved().await?, None);
    let changed = sqlx::query("UPDATE decisions.evidence SET value = 'false' WHERE item_key = $1")
        .bind(&key)
        .execute(pool)
        .await;
    assert!(changed.is_err(), "a row of evidence is never changed");
    Ok(())
}

#[tokio::test]
async fn an_equal_label_read_from_another_text_is_the_next_observation() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let key = format!("test:{}", Uuid::new_v4());
    let first = seen(&key, "true");
    let of = |detail: serde_json::Value| Observation {
        detail,
        ..first.clone()
    };
    let with = |digest: &str| of(json!({ "dialogue_digest": digest }));
    assert_eq!(observe(&stage.persist, &[with("a")]).await?, 1);
    assert_eq!(observe(&stage.persist, &[with("a")]).await?, 0);
    assert_eq!(observe(&stage.persist, &[of(json!({ "n": 1 }))]).await?, 0);
    assert_eq!(observe(&stage.persist, &[with("b")]).await?, 1);
    assert_eq!(observe(&stage.persist, &[with("b")]).await?, 0);
    Ok(())
}
