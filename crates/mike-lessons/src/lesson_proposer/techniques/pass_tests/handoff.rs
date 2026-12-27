use super::*;

async fn shared_note(
    world: &World,
    writer: &WorkedFind,
    reader: &WorkedFind,
) -> anyhow::Result<()> {
    let note = "/tmp/fixture/.claude/projects/-project/memory/fixture.md";
    sqlx::query(
        "WITH calls AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id, created_at)
             SELECT gen_random_uuid()::text, r.id, 1, 'Bash', jsonb_build_object('command', cmd),
                    r.session_id, now() - ago
               FROM (VALUES ($1::bigint, $2::text, interval '4 minutes'),
                            ($3::bigint, $4::text, interval '2 minutes')) AS fixture(req, cmd, ago)
               JOIN requests.requests r ON r.id = req
             RETURNING id, request_id, session_id, created_at)
         INSERT INTO tools.results (request_id, tool_use_id, ord, session_id, created_at,
                                    is_error, content, content_sha256, content_bytes)
         SELECT request_id, id, 1, session_id, created_at + interval '1 second',
                false, '\"done\"', 'sha', 4 FROM calls",
    )
    .bind(writer.request_id)
    .bind(format!("p='{note}'\nopen(p,'w').write(text)"))
    .bind(reader.request_id)
    .bind(format!("cat {note}"))
    .execute(world.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn passing_on_a_project_note_does_not_prove_the_method_independently() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let same = json!({ "relation": "same_method", "lesson": "L1", "document": "", "reason": "" });
    world.answers(drafted("12 passed"), same).await;
    let first = world.worked(None).await?;
    assert_eq!(world.read(&first).await.created, 1);

    let reader = world.worked(None).await?;
    let resumed = world.worked(Some(reader.session_id)).await?;
    let (example, _) = world.example().await?;
    let independent = || {
        sqlx::query_scalar::<_, bool>(include_str!(
            "../../../store/persistence/lessons/proposals/worked_examples/independent.sql"
        ))
        .bind(example)
        .bind(resumed.session_id)
        .bind(resumed.request_id)
        .fetch_one(world.handle.pool())
    };
    assert!(
        independent().await?,
        "the unrelated parent has seen nothing"
    );
    shared_note(&world, &first, &reader).await?;
    assert!(!independent().await?, "resuming keeps the parent's note");
    sqlx::query("UPDATE sessions.sessions SET parent_via = 'clear' WHERE id = $1")
        .bind(resumed.session_id)
        .execute(world.handle.pool())
        .await?;
    assert!(independent().await?, "a clear drops the parent's note");
    assert_eq!(world.read(&reader).await.backed, 1);
    assert_eq!(world.corroborated().await, 0, "the method was passed on");

    world.db.cleanup().await
}
