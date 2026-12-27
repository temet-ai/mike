use sqlx::PgPool;
use uuid::Uuid;

use crate::store::persistence::test_support::TestDb;

const PROOFS: &str = r#"
WITH message AS (
    INSERT INTO mailbox.messages (message_uuid, body) VALUES ($2, 'before')
    RETURNING message_uuid, body
), allowed AS (
    INSERT INTO decisions.learning_sources
           (point, axis, source, version, writer, role, observes, reason, measured_outcome_version)
    VALUES ($1, '*', 'observed', 1, 'session', 'fit', 'observed', 'test', 1),
           ($1, '*', 'hint', 1, 'session', 'fit', 'indirect', 'test', NULL),
           ($1, 'retired', 'special', 1, 'session', 'fit', 'observed', 'test', 1)
), examples AS (
    INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, decided_at, available_at, features,
            target, writer, source, source_key, revision, origins)
    SELECT $1, 'v', axis, axis, axis, now(), now(), '{}', 'true', 'session',
           CASE axis WHEN 'retired' THEN 'special' ELSE 'observed' END, 'original', 1,
           CASE axis WHEN 'changed_origin' THEN jsonb_build_array(jsonb_build_object(
               'kind', 'message', 'id', m.message_uuid, 'digest', decisions.learning_text_digest(m.body)))
               ELSE '[]' END
      FROM unnest(ARRAY['valid', 'legacy', 'legacy_null', 'withdrawn', 'changed', 'changed_origin',
                        'new_context', 'conflict', 'resolved', 'unpinned', 'new_version',
                        'writer', 'review', 'reserved', 'retired', 'empty', 'bad_shape',
                        'overflow', 'wrong_axis']) AS axis
     CROSS JOIN message m
    RETURNING id, axis
), models AS (
    INSERT INTO decisions.learning_artifacts (point, variant, axis, digest, format, model)
    SELECT $1, 'v', axis, repeat('a', 64), 1, '{}' FROM examples
    RETURNING id, axis
)
INSERT INTO decisions.learning_runs
       (point, variant, axis, manifest_digest, train_ids, calibration_ids, test_ids, reserved_ids,
        windows, counts, policy, metrics, decision, reason, artifact_id, code_version, started_at)
SELECT $1, 'v', m.axis, repeat('a', 64), '{}', '{}',
       CASE WHEN m.axis IN ('legacy', 'legacy_null', 'valid') THEN ARRAY[e.id] ELSE '{}' END,
       '{}', '{}', '{}', '{}',
       CASE m.axis
         WHEN 'legacy' THEN '{}'::jsonb
         WHEN 'legacy_null' THEN '{"live_test": null}'::jsonb
         WHEN 'empty' THEN '{"live_test": {"example_ids":[]}}'::jsonb
         WHEN 'bad_shape' THEN '{"live_test": {"example_ids":"not an array"}}'::jsonb
         WHEN 'overflow' THEN '{"live_test": {"example_ids":[9223372036854775808]}}'::jsonb
         ELSE jsonb_build_object('live_test', jsonb_build_object('example_ids', ARRAY[e.id]))
       END, 'activated', 'test', m.id, 'test', now()
  FROM models m
  JOIN examples e ON e.axis = CASE m.axis WHEN 'wrong_axis' THEN 'valid' ELSE m.axis END
"#;

const CHANGES: &str = r#"
WITH edited AS (
    UPDATE mailbox.messages SET body = 'after' WHERE message_uuid = $2
), retired AS (
    UPDATE decisions.learning_sources SET source = 'gone'
     WHERE point = $1 AND axis = 'retired' AND source = 'special'
), overrides AS (
    INSERT INTO decisions.learning_sources
           (point, axis, source, version, writer, role, observes, reason, measured_outcome_version)
    SELECT $1, axis, 'observed', CASE axis WHEN 'new_version' THEN 2 ELSE 1 END,
           CASE axis WHEN 'writer' THEN 'code' ELSE 'session' END,
           CASE axis WHEN 'review' THEN 'review' WHEN 'reserved' THEN 'test_only' ELSE 'fit' END,
           'updated', 'test', CASE axis WHEN 'unpinned' THEN NULL WHEN 'new_version' THEN 2 ELSE 1 END
      FROM unnest(ARRAY['unpinned', 'new_version', 'writer', 'review', 'reserved']) AS axis
), revised AS (
    INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, decided_at, available_at, features,
            target, incumbent, writer, source, source_key, revision, withdrawn)
    SELECT point, variant, axis, item_key, group_key, decided_at, available_at,
           CASE axis WHEN 'new_context' THEN '{"signal":1}'::jsonb ELSE features END,
           CASE WHEN axis IN ('changed', 'legacy_null') THEN 'false' ELSE target END,
           'true', writer, source, source_key, 2, axis = 'withdrawn'
      FROM decisions.learning_examples
     WHERE point = $1 AND axis IN ('legacy', 'legacy_null', 'changed', 'withdrawn', 'new_context')
)
INSERT INTO decisions.learning_examples
       (point, variant, axis, item_key, group_key, decided_at, available_at, features,
        target, writer, source, source_key, revision, withdrawn)
SELECT e.point, e.variant, e.axis, e.item_key, e.group_key, e.decided_at, e.available_at, '{}',
       'false', e.writer, 'hint', 'other', r, r = 2
  FROM decisions.learning_examples e
 CROSS JOIN LATERAL generate_series(1, CASE e.axis WHEN 'resolved' THEN 2 ELSE 1 END) AS r
 WHERE e.point = $1 AND e.axis IN ('conflict', 'resolved')
"#;

async fn invalidated(pool: &PgPool, point: &str) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT axis FROM decisions.learning_runs
          WHERE point = $1 AND decisions.learning_proof_changed(artifact_id)
          ORDER BY axis COLLATE \"C\"",
    )
    .bind(point)
    .fetch_all(pool)
    .await?)
}

#[tokio::test]
async fn live_proof_after_revision_or_loss_of_approval_requires_retesting() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let pool = persist.pool();
    let point = format!("proof_{}", Uuid::new_v4().simple());
    let message = Uuid::new_v4();
    sqlx::query(PROOFS)
        .bind(&point)
        .bind(message)
        .execute(pool)
        .await?;
    let before = invalidated(pool, &point).await?;
    sqlx::query(CHANGES)
        .bind(&point)
        .bind(message)
        .execute(pool)
        .await?;
    let after = invalidated(pool, &point).await?;
    db.cleanup().await?;
    assert_eq!(before, ["bad_shape", "empty", "overflow", "wrong_axis"]);
    assert_eq!(
        after,
        [
            "bad_shape",
            "changed",
            "changed_origin",
            "conflict",
            "empty",
            "legacy_null",
            "new_context",
            "new_version",
            "overflow",
            "reserved",
            "retired",
            "review",
            "unpinned",
            "withdrawn",
            "writer",
            "wrong_axis",
        ]
    );
    Ok(())
}
