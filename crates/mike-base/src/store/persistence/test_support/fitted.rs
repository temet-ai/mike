use sqlx::PgPool;

use crate::llm::decisions::learning::model::{FORMAT, Model};

pub async fn seed_fitted_model(
    pool: &PgPool,
    (point, variant, axis): (&str, &str, &str),
    model: &Model,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH allowed AS (
            INSERT INTO decisions.learning_sources
                   (point, axis, source, version, writer, role, observes, reason)
            VALUES ($1, $3, 'seeded', 1, 'code', 'fit', 'a test event', 'a test')
            ON CONFLICT DO NOTHING
        ), example AS (
            INSERT INTO decisions.learning_examples
                   (point, variant, axis, item_key, group_key, decided_at, available_at, features,
                    target, writer, source, source_key, revision)
            VALUES ($1, $2, $3, 'seeded', 'seeded', now(), now(), '{}', 'true', 'code', 'seeded',
                    'seeded', 1)
            RETURNING id
        ), artifact AS (
            INSERT INTO decisions.learning_artifacts (point, variant, axis, digest, format, model)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id
        )
        INSERT INTO decisions.learning_runs
               (point, variant, axis, manifest_digest, train_ids, calibration_ids, test_ids,
                reserved_ids, windows, counts, policy, decision, reason, artifact_id, code_version,
                started_at)
        SELECT $1, $2, $3, $4, ARRAY[example.id], '{}', '{}', '{}', '{}', '{}', '{}', 'kept',
               'a test', artifact.id, 'test', now()
          FROM example, artifact
        RETURNING artifact_id",
    )
    .bind(point)
    .bind(variant)
    .bind(axis)
    .bind(model.digest())
    .bind(FORMAT)
    .bind(serde_json::to_value(model)?)
    .fetch_one(pool)
    .await?)
}
