use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use super::super::ledger::{self, Ledger, LeftOpen};
use super::super::state::state;
use super::{Exchange, load, numbers};
use crate::point_evidence::numbers::size;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn asked(message: &str, reply: &str) -> Exchange {
    Exchange {
        prompt_kind: Some("genuine".to_owned()),
        message: message.to_owned(),
        closing_reply: Some(reply.to_owned()),
        closed: true,
        ..Exchange::default()
    }
}

#[test]
fn state_holds_every_exchange_whole_and_in_order() {
    let exchanges: Vec<Exchange> = (0..12)
        .map(|n| {
            asked(
                &format!("ask {n} {}", "a".repeat(200)),
                &format!("reply {n}"),
            )
        })
        .collect();
    let state = state(&exchanges, Some(&Ledger::default()));
    let shown = state["exchanges"].as_array().cloned().unwrap_or_default();
    assert_eq!(shown.len(), 12);
    for (n, exchange) in shown.iter().enumerate() {
        assert_eq!(exchange["message"], format!("ask {n} {}", "a".repeat(200)));
        assert_eq!(exchange["closing_reply"], format!("reply {n}"));
    }
}

#[test]
fn numbers_are_taken_from_all_exchanges_however_long_the_session_is() {
    let mut exchanges: Vec<Exchange> = (0..400).map(|_| asked("ask", &"b".repeat(2_000))).collect();
    exchanges.push(Exchange {
        closing_reply: Some("Shall I push?".to_owned()),
        ..asked("Don't push yet.", "")
    });
    exchanges.push(Exchange {
        closing_reply: None,
        ..asked("And now?", "")
    });
    let found = numbers(&exchanges);
    let of = |name: &str| found.get(&format!("said.{name}")).cloned();
    assert_eq!(of("asks"), Some(json!(size(402))));
    assert_eq!(of("replies_size"), Some(json!(size(400 * 2_000 + 13))));
    assert_eq!(of("asks_without_reply"), Some(json!(size(1))));
    assert_eq!(of("last_reply_ends_on_question"), Some(json!(1.0)));
    assert_eq!(of("ends_answered"), Some(json!(0.0)));
}

#[tokio::test]
async fn load_gives_what_was_known_then_each_message_and_the_reply_that_closed_its_turn()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let mut tx = persist.pool().begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(
        "../../../../tests/fixtures/session_judge_exchanges.sql"
    ))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let at: DateTime<Utc> = "2026-12-01T11:00:00Z".parse()?;
    let found = load(&persist, 1, at).await.unwrap_or_default();
    let shown: Vec<_> = found.iter().map(Exchange::facts).collect();
    assert_eq!(
        json!(shown),
        json!([
            {"from": "operator", "message": "Why did it stop?", "closing_reply": "The disk was full."},
            {"from": "operator", "message": "Clean it up.",
             "no_closing_reply": "the next message came while it worked"},
            {"from": "operator", "message": "And push.", "closing_reply": "Pushed."},
            {"from": "task notification", "closing_reply": "The check passed."},
            {"from": "operator", "message": "Finish both.", "no_closing_reply": "it was cut off"},
            {"from": "operator", "message": "One more thing.",
             "no_closing_reply": "the turn is still open"},
        ])
    );
    let counted = ledger::load(&persist, 1, at).await.unwrap_or_default();
    assert_eq!((counted.turns, counted.operator_prompts), (6, 5));
    assert!(counted.left_open().is_empty(), "turn 6 ended later");
    let later = ledger::load(&persist, 1, at + Duration::minutes(35)).await;
    let later = later.unwrap_or_default();
    assert_eq!(later.left_open(), [LeftOpen::AsksTheOperator]);
    persist.pool().close().await;
    db.cleanup().await
}
