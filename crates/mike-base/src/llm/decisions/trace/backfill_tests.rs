use serde_json::{Value, json};

use super::fill_from_records;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

struct Old {
    point: &'static str,
    questions: Value,
    answers: Value,
    composed: Value,
    applied: Option<&'static str>,
    model: &'static str,
    mode: &'static str,
}

impl Old {
    async fn put(self, persist: &PersistHandle) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO decisions.records
                    (created_at, point, mode, question_set, question_set_hash, model_requested,
                     state, questions, request_body, outcome, answers, composed, applied,
                     operator_turn_id)
             VALUES (now() - interval '20 hours', $1, $2, 'old_v1', 'h', $3, '{\"a\": 1}', $4, '{}',
                     'ok', $5, $6, $7, 55)
             RETURNING id",
        )
        .bind(self.point)
        .bind(self.mode)
        .bind(self.model)
        .bind(self.questions)
        .bind(self.answers)
        .bind(self.composed)
        .bind(self.applied)
        .fetch_one(persist.pool())
        .await?)
    }
}

fn question() -> Value {
    json!({"type": "noul", "instructions": "So?", "criteria": {"true": "y", "false": "n"}})
}

fn yes(p: f64) -> Value {
    json!({"type": "noul", "noul": p})
}

#[tokio::test]
async fn older_records_get_their_items_once_and_what_cannot_be_read_is_counted()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let lessons = Old {
        point: "lesson_supply",
        questions: json!({"lesson_1": question(), "lesson_2": question(), "lesson_3": question()}),
        answers: json!({"lesson_1": yes(0.9), "lesson_2": yes(0.1), "lesson_3": yes(0.2)}),
        composed: json!({"verdict": {
            "keep": [1], "hold": [2, 3], "let_through": [3], "let_through_chance": 0.05,
        }}),
        applied: Some("held"),
        model: "local/m",
        mode: "on",
    }
    .put(&persist)
    .await?;
    let verdict = Old {
        point: "supply_verdict",
        questions: json!({"acted": question(), "met": question()}),
        answers: json!({"acted": yes(0.9), "met": yes(0.9)}),
        composed: json!({"verdict": {"item_id": 812, "verdict": "used"}}),
        applied: Some("labelled"),
        model: "typesafe/jev-1.14",
        mode: "on",
    };
    verdict.put(&persist).await?;
    let unreadable = Old {
        point: "turn_judge",
        questions: json!({"q": {"type": "essay"}}),
        answers: json!({}),
        composed: json!({}),
        applied: None,
        model: "local/m",
        mode: "shadow",
    };
    unreadable.put(&persist).await?;

    let pass = fill_from_records(&persist, 1_000).await?;
    assert_eq!((pass.read, pass.added, pass.done), (3, 2, true));
    assert_eq!(pass.left_out["its questions cannot be read"], 1);
    let again = fill_from_records(&persist, 1_000).await?;
    assert_eq!((again.read, again.added, again.done), (0, 0, true));

    let rows: Vec<(String, String, Option<f64>, Option<String>)> = sqlx::query_as(
        "SELECT item_key, action, chance, overridden_by FROM decisions.decided_items
          WHERE record_id = $1 ORDER BY question_key",
    )
    .bind(lessons)
    .fetch_all(persist.pool())
    .await?;
    let row = |lesson: &str, action: &str| {
        (
            format!("turn:55/lesson:{lesson}"),
            action.to_owned(),
            None,
            None,
        )
    };
    assert_eq!(
        rows,
        [
            row("1", "sent"),
            row("2", "held"),
            (
                "turn:55/lesson:3".to_owned(),
                "sent".to_owned(),
                Some(0.05),
                Some("let_through".to_owned())
            ),
        ]
    );
    let judged: Vec<(String, String, String, Value)> = sqlx::query_as(
        "SELECT item_key, method, captured, state FROM decisions.decided_items
          WHERE point = 'supply_verdict' ORDER BY question_key",
    )
    .fetch_all(persist.pool())
    .await?;
    let of_the_item = (
        "supplied_item:812".to_owned(),
        "outside_model".to_owned(),
        "backfill".to_owned(),
        json!({"a": 1}),
    );
    assert_eq!(judged, vec![of_the_item; 2]);
    persist.pool().close().await;
    db.cleanup().await
}
