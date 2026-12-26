use crate::dossier::ask_again_fixture::Fixture;

#[tokio::test]
async fn a_message_typed_while_the_turn_still_runs_is_the_reply_to_the_turn_before()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let session = f.session(None).await?;
    let asked = f.prompt(session, 0, "fix the parser for tabs").await?;
    let typed_ahead = f
        .prompt(session, 5, "no, the parser of the other crate")
        .await?;
    f.prompt(session, 9, "good, now write the changelog")
        .await?;
    sqlx::query(
        "WITH in_a_loop AS (
             UPDATE requests.requests r SET turn_type_id = tt.id
               FROM requests.turn_types tt WHERE tt.code = 'tool_loop' AND r.id = $1)
         UPDATE memory.operator_turns SET opened_by = 'operator' WHERE start_request_id = $1",
    )
    .bind(typed_ahead)
    .execute(f.persist.pool())
    .await?;

    f.build(&[session], None).await?;

    let reply: Option<i64> = sqlx::query_scalar(
        "SELECT f.next_genuine_request_id
           FROM memory.turn_facts f
           JOIN memory.operator_turns t ON t.id = f.operator_turn_id
          WHERE t.start_request_id = $1",
    )
    .bind(asked)
    .fetch_one(f.persist.pool())
    .await?;
    assert_eq!(reply, Some(typed_ahead));
    f.cleanup().await
}
