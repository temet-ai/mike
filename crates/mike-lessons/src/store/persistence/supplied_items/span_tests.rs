use chrono::{Duration, Utc};

use super::tests::{Fixture, any_session};
use super::{PendingVerdict, SuppliedLesson, TOOL_LINE_BYTES, cut_bytes, tool_line};
use crate::lesson_cache::assignment::SentBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{NARRATED_ANSWER, narrate_turn, seed_final_answers};

impl Fixture {
    async fn turns(&self) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT operator_turn_id FROM requests.requests WHERE id = ANY($1) ORDER BY id",
        )
        .bind(&self.requests)
        .fetch_all(self.handle.pool())
        .await?)
    }

    async fn supply_first_turn(&self) -> anyhow::Result<()> {
        let lesson = SuppliedLesson {
            lesson_id: self.lessons[0],
            route: "proxy",
            score: Some(0.75),
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
        };
        self.handle
            .lessons()
            .record_supplied_lessons(
                self.requests[0],
                self.session,
                &[lesson],
                Default::default(),
            )
            .await?;
        Ok(())
    }

    async fn window(&self, turn: i64, span: &[i64]) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE memory.turn_facts SET reply_window_segment_ids = $2 WHERE operator_turn_id = $1",
        )
        .bind(turn)
        .bind(span)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    async fn tool_use(
        &self,
        request: i64,
        ord: i32,
        name: &str,
        input: serde_json::Value,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO tools.uses
                 (wire_tool_use_id, request_id, ord, tool_name, input, file_path, session_id)
             SELECT 'toolu_span_' || $1 || '_' || $2, r.id, $2, $3, $4, $4 ->> 'file_path',
                    r.session_id
               FROM requests.requests r WHERE r.id = $1",
        )
        .bind(request)
        .bind(ord)
        .bind(name)
        .bind(input)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    async fn pending(&self) -> anyhow::Result<Vec<PendingVerdict>> {
        let now = Utc::now() + Duration::hours(1);
        Ok(self
            .handle
            .lessons()
            .supplied_items_pending_verdict(10, now - Duration::days(14), now, &any_session())
            .await?)
    }
}

#[tokio::test]
async fn pending_verdict_carries_machine_turns_up_to_next_genuine_message() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let pool = f.handle.pool();
    let turns = f.turns().await?;
    sqlx::query(
        "UPDATE memory.operator_turns
            SET opened_by = CASE WHEN id = $1 THEN 'operator' ELSE 'machine' END,
                user_prompt = 'prompt of ' || id,
                final_assistant_text = 'reply of ' || id
          WHERE id = ANY($2)",
    )
    .bind(turns[0])
    .bind(&turns)
    .execute(pool)
    .await?;
    seed_final_answers(pool, &turns).await?;
    f.window(turns[0], &[turns[2], turns[1]]).await?;
    f.supply_first_turn().await?;
    f.tool_use(
        f.requests[0],
        0,
        "Read",
        serde_json::json!({"file_path": "/repo/a.rs"}),
    )
    .await?;
    f.tool_use(
        f.requests[2],
        0,
        "Bash",
        serde_json::json!({"command": "gh pr merge 273 --squash", "description": "merge"}),
    )
    .await?;
    f.tool_use(
        f.requests[2],
        1,
        "Write",
        serde_json::json!({"file_path": "/repo/big.rs", "content": "x".repeat(50_000)}),
    )
    .await?;

    let pending = f.pending().await?;
    let item = pending
        .iter()
        .find(|p| p.turn_id == turns[0])
        .ok_or_else(|| anyhow::anyhow!("supplied item not pending"))?;
    assert_eq!(item.supplied_tool_calls, vec!["Read /repo/a.rs".to_owned()]);
    let ids: Vec<i64> = item.span.iter().map(|t| t.turn_id).collect();
    assert_eq!(ids, vec![turns[1], turns[2]], "machine turns in order");
    assert_eq!(item.span[0].final_reply, format!("reply of {}", turns[1]));
    assert_eq!(item.span[1].final_reply, format!("reply of {}", turns[2]));
    assert_eq!(item.span[1].opened_by.as_deref(), Some("machine"));
    let calls = &item.span[1].tool_calls;
    assert_eq!(calls.len(), 2);
    assert!(calls[0].contains("gh pr merge 273 --squash"), "{calls:?}");
    assert_eq!(calls[1], "Write /repo/big.rs");
    assert!(calls.iter().all(|line| line.len() <= TOOL_LINE_BYTES));
    assert!(item.span[0].tool_calls.is_empty());
    Ok(())
}

#[tokio::test]
async fn pending_verdict_waits_for_open_span_turn_and_missing_facts() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let pool = f.handle.pool();
    let turns = f.turns().await?;
    f.window(turns[0], &[turns[1]]).await?;
    f.supply_first_turn().await?;
    sqlx::query("UPDATE memory.operator_turns SET closed_at = NULL WHERE id = $1")
        .bind(turns[1])
        .execute(pool)
        .await?;
    assert!(
        f.pending().await?.iter().all(|p| p.turn_id != turns[0]),
        "a span turn still open holds the item back"
    );

    sqlx::query("UPDATE memory.operator_turns SET closed_at = now() WHERE id = $1")
        .bind(turns[1])
        .execute(pool)
        .await?;
    assert!(f.pending().await?.iter().any(|p| p.turn_id == turns[0]));

    sqlx::query("DELETE FROM memory.turn_facts WHERE operator_turn_id = $1")
        .bind(turns[0])
        .execute(pool)
        .await?;
    assert!(
        f.pending().await?.iter().all(|p| p.turn_id != turns[0]),
        "a supplied turn without a facts row is not judged yet"
    );
    Ok(())
}

#[test]
fn tool_line_keeps_the_main_argument_on_one_line_within_200_bytes() {
    assert_eq!(
        tool_line("Bash", None, Some("cargo test\n  -p mike")),
        "Bash cargo test -p mike"
    );
    assert_eq!(tool_line("Edit", Some("/a.rs"), None), "Edit /a.rs");
    assert_eq!(tool_line("TodoWrite", None, None), "TodoWrite");
    let long = tool_line("Bash", None, Some(&"é".repeat(400)));
    assert!(long.len() <= TOOL_LINE_BYTES);
    assert!(long.ends_with('…'));
    assert_eq!(cut_bytes("short", 200), "short");
}

#[tokio::test]
async fn pending_verdict_and_lesson_context_read_the_closing_answer() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let turns = f.turns().await?;
    f.window(turns[0], &[turns[2]]).await?;
    f.supply_first_turn().await?;
    narrate_turn(f.handle.pool(), turns[0]).await?;
    narrate_turn(f.handle.pool(), turns[2]).await?;

    let pending = f.pending().await?;
    let latest = f.handle.lessons().latest_turn_texts(f.session).await?;

    let item = pending
        .iter()
        .find(|p| p.turn_id == turns[0])
        .ok_or_else(|| anyhow::anyhow!("supplied item not pending"))?;
    assert_eq!(item.final_reply.as_deref(), Some(NARRATED_ANSWER));
    assert_eq!(item.span[0].final_reply, NARRATED_ANSWER);
    assert_eq!(
        latest.map(|(_, answer)| answer).as_deref(),
        Some(NARRATED_ANSWER)
    );
    f._db.cleanup().await
}
