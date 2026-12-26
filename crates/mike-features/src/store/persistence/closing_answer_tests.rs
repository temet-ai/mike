use uuid::Uuid;

use crate::judge_worker::session_poll::jev::whole_session_now;
use crate::steerer::correction_classifier::{Said, turn_the_message_answers};
use crate::store::persistence::test_support::{
    NARRATED_ANSWER, TestDb, narrate_turn, seed_project, seed_session_turns,
};

#[tokio::test]
async fn session_digest_and_correction_classifier_read_the_closing_answer() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let persist = server.acquire().await?.persist().await?;
    let uuid = Uuid::new_v4();
    let project = seed_project(persist.pool(), &format!("/closing-answer/{uuid}")).await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    seed_session_turns(persist.pool(), &uuid.to_string(), project, 2).await?;
    let turns: Vec<(i64, i64)> = sqlx::query_as(
        "WITH asked AS (
             UPDATE memory.operator_turns SET user_prompt = 'Why did it stop?'
              WHERE session_id = $1 RETURNING id, start_request_id)
         SELECT id, start_request_id FROM asked ORDER BY start_request_id",
    )
    .bind(session)
    .fetch_all(persist.pool())
    .await?;
    let (first, _) = turns[0];
    let (second, next_request) = turns[1];
    narrate_turn(persist.pool(), first).await?;
    sqlx::query("UPDATE memory.operator_turns SET closed_at = NULL WHERE id = $1")
        .bind(second)
        .execute(persist.pool())
        .await?;

    let whole = whole_session_now(&persist, session).await;
    let whole = whole.ok_or_else(|| anyhow::anyhow!("the session was not read"))?;
    let said: Vec<Option<&str>> = whole
        .exchanges
        .iter()
        .map(|e| e.closing_reply.as_deref())
        .collect();
    assert_eq!(said, vec![Some(NARRATED_ANSWER), None]);
    let message = Said {
        session_id: session,
        message_id: next_request,
        text: "Why did it stop?",
    };
    assert_eq!(
        turn_the_message_answers(&persist, message)
            .await
            .exchange()
            .and_then(|exchange| exchange.answer)
            .as_deref(),
        Some(NARRATED_ANSWER)
    );
    Ok(())
}
