use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::{ModelJudge, jev, judge_batch};
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::reminders::supply_floor::rows_tests::stub;
use crate::settings::SettingsOverlay;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

const BRIEF: &str = "TemeT: build step 3 of the plan";
const NEXT: &str = "Fix these, from the review: the narrow test was never run";

async fn supply_a_launcher_turn(f: &Fixture) -> anyhow::Result<()> {
    f.handle
        .lessons()
        .record_supplied_lessons(
            f.requests[0],
            f.session,
            &[lesson(f.lessons[0], "proxy", None)],
            Default::default(),
        )
        .await?;
    sqlx::query("UPDATE requests.requests SET human_prompt = $2 WHERE id = $1")
        .bind(f.requests[1])
        .bind(NEXT)
        .execute(f.handle.pool())
        .await?;
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = $2, opened_by = 'launcher' WHERE start_request_id = $1")
        .bind(f.requests[0])
        .bind(BRIEF)
        .execute(f.handle.pool())
        .await?;
    sqlx::query(
        "UPDATE memory.turn_facts SET prompt_kind = 'launcher', next_state = 'resolved',
                next_genuine_request_id = $2 WHERE max_request_id = $1",
    )
    .bind(f.requests[0])
    .bind(f.requests[1])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

fn answers() -> Value {
    json!({
        "model": "typesafe/jev-1.14",
        "answers": {
            "situation_met": {"type": "noul", "noul": 0.9},
            "next_message_corrects_memory": {"type": "noul", "noul": 0.9},
            "acted_on_memory": {"type": "noul", "noul": 0.1}
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

#[tokio::test]
async fn launcher_turn_is_judged_with_the_programs_next_prompt() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supply_a_launcher_turn(&f).await?;
    let server = stub(200, answers()).await;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    let overlay = SettingsOverlay::default();
    let decider = Decider::with_mode(&client, &f.handle, &overlay, jev::POINT, DecisionMode::On)
        .ok_or_else(|| anyhow::anyhow!("no supply decider"))?;
    let fallback = ModelJudge {
        llm: Err("no model in this test".to_owned()),
        model: "claude/sonnet".to_owned(),
        system: String::new(),
    };
    let judge = jev::JevJudge::new(&fallback, decider);
    let now = Utc::now() + Duration::hours(1);

    let pass = judge_batch(&f.handle, &judge, now).await;
    assert_eq!((pass.judged, pass.failed), (1, 0));

    let sent = server
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("requests unavailable"))?;
    let body: Value = serde_json::from_slice(&sent[0].body)?;
    let body = body.to_string();
    assert!(body.contains("program_next_message"), "{body}");
    assert!(body.contains(NEXT), "{body}");
    assert!(!body.contains("operator_next_message"), "{body}");

    let (verdict, set, input): (String, Option<String>, String) = sqlx::query_as(
        "SELECT v.verdict, v.question_set, v.input_text FROM memory.supplied_item_verdicts v",
    )
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(verdict, "corrected_anyway");
    assert_eq!(set.as_deref(), Some(jev::PROGRAM_QUESTION_SET));
    assert!(input.contains(BRIEF) && input.contains(NEXT), "{input}");
    assert!(input.contains("<<<program's next prompt"), "{input}");

    let history = f.handle.lessons().supply_history_progress().await?;
    assert_eq!(history.pending, 0, "the program's set is a current one");
    let again = judge_batch(&f.handle, &judge, now).await;
    assert_eq!((again.judged, again.rejudged), (0, 0));
    Ok(())
}
