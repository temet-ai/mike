use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::super::later::pauses;
use super::super::later_fixture::seed;
use super::{next_turn_in, quality, rebuilders};
use crate::llm::decisions::learning::digest_of;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[test]
fn next_turn_in_reads_only_the_key_of_a_pause() {
    assert_eq!(next_turn_in("turn:55"), Some(55));
    for other in ["turn:", "turn:x", "turn:55/check_happened", "request:5", ""] {
        assert_eq!(next_turn_in(other), None, "{other}");
    }
}

async fn rebuilt(persist: &PersistHandle, source: &str, key: &str) -> anyhow::Result<Value> {
    let known = rebuilders();
    let Some(one) = known.iter().find(|one| one.source == source) else {
        anyhow::bail!("{source} has no rebuilder");
    };
    Ok((one.rebuild)(persist, key).await?.unwrap_or_default())
}

fn digest(text: &Value) -> String {
    digest_of(&text["state"], &text["questions"])
}

#[tokio::test]
async fn a_rebuilt_text_is_the_session_as_it_was_at_that_pause() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    seed(&persist).await?;
    pauses(&persist, Utc::now() - Duration::days(1)).await?;
    let stored: Vec<(String, String, String, bool)> = sqlx::query_as(
        "SELECT e.source, e.source_key, e.ask_digest, t.example_id IS NOT NULL
           FROM decisions.learning_examples e
           LEFT JOIN decisions.learning_texts t ON t.example_id = e.id
          ORDER BY e.source_key",
    )
    .fetch_all(persist.pool())
    .await?;
    let kept: Vec<(&str, bool)> = stored
        .iter()
        .map(|(_, key, _, has_text)| (key.as_str(), *has_text))
        .collect();
    assert_eq!(
        kept,
        [("turn:22", true), ("turn:62", false), ("turn:82", true)]
    );
    for (source, key, wanted, _) in &stored {
        assert_eq!(&digest(&rebuilt(&persist, source, key).await?), wanted);
    }

    let sources: Vec<(String, i32, Option<i32>)> = sqlx::query_as(
        "SELECT source, version, measured_outcome_version FROM decisions.learning_sources
          WHERE point = 'session_judge' AND source = ANY ($1) ORDER BY source",
    )
    .bind(
        rebuilders()
            .iter()
            .map(|one| one.source)
            .collect::<Vec<_>>(),
    )
    .fetch_all(persist.pool())
    .await?;
    let sources: Vec<_> = sources
        .iter()
        .map(|(source, version, measured)| (source.as_str(), *version, *measured))
        .collect();
    assert_eq!(
        sources,
        [
            ("operator_named_share_v1", 2, None),
            ("operator_on_return_v1", 2, None),
            ("operator_scored_session_v1", 2, Some(2)),
            ("session_went_on_alone_v1", 2, Some(2)),
        ]
    );

    let on_return = "operator_on_return_v1";
    let third = rebuilt(&persist, on_return, "turn:33").await?;
    assert_eq!(
        third["state"]["exchanges"],
        json!([
            {"from": "operator", "message": "write the migration", "closing_reply": "It is written."},
            {"from": "operator", "message": "use the postgres container for this",
             "no_closing_reply": "it was cut off"},
        ])
    );
    let of_quality = quality(&persist, "turn:33").await?.unwrap_or_default();
    assert_eq!(digest(&of_quality), digest(&third));
    assert_eq!(of_quality["question_key"], "quality");
    assert_eq!(third["question_key"], "outcome");
    for question in ["outcome", "quality"] {
        assert!(third["questions"].get(question).is_some(), "{question}");
    }

    for missing in ["turn:21", "turn:999", "request:3100"] {
        let found = rebuilt(&persist, on_return, missing).await?;
        assert_eq!(found, Value::Null, "{missing}");
    }
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = 'other words' WHERE id = 61")
        .execute(persist.pool())
        .await?;
    let changed = rebuilt(&persist, on_return, "turn:62").await?;
    assert_ne!(digest(&changed), stored[1].2);
    persist.pool().close().await;
    db.cleanup().await
}
