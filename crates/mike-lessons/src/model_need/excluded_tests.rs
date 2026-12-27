use super::*;

#[tokio::test]
async fn excluded_work_removes_its_observation_and_its_lesson_but_keeps_other_work()
-> anyhow::Result<()> {
    let f = worked_in(3).await?;
    let recipient = turn_in(1, PROVEN);
    let clean = turn_in(2, PROVEN);
    let cases = [
        held(PROVEN, json!({})),
        held(recipient, json!({})),
        held(clean, json!({"text": "Run `scripts/format`."})),
    ];
    let ids = draws(&f, &cases).await?;
    let [shared, from_excluded, control] = ids[..] else {
        anyhow::bail!("expected three lessons, got {ids:?}");
    };
    receipts(&f, &[settled(clean, shared, "used")]).await?;
    let exclusion: i64 = sqlx::query_scalar(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES (gen_random_uuid()::text, '{}', '{}', 'test') RETURNING id
         ), author AS (
             UPDATE memory.lessons l SET session_id = r.session_id
               FROM requests.requests r WHERE l.id = $1 AND r.id = $2
             RETURNING l.session_id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT author.session_id, 'probe_prompt', batch.id FROM author CROSS JOIN batch
         RETURNING id",
    )
    .bind(from_excluded)
    .bind(f.requests[PROVEN])
    .fetch_one(f.handle.pool())
    .await?;

    let held = (Basis::Withheld, Outcome::Did);
    let used = (Basis::Supplied, Outcome::Did);
    let kept = Found::from([(shared, vec![used]), (control, vec![held])]);
    assert_eq!(found(&f).await?, kept);

    change(
        &f,
        "UPDATE eval.population_exclusions SET withdrawn_at = now() WHERE id = $1",
        exclusion,
    )
    .await?;
    let restored = Found::from([
        (shared, vec![held, used]),
        (from_excluded, vec![held]),
        (control, vec![held]),
    ]);
    assert_eq!(found(&f).await?, restored);
    Ok(())
}
