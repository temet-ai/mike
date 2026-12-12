use mike::analysis::EmbeddingService;
use mike::embed_worker::knowledge_key::keys_for;
use mike::lesson_worker::vector_repair::EmbeddingWork;
use mike::semantic::SemanticHandle;
use mike::semantic::record::{RecordLoop, RecordWorker};
use mike::store::operator_turns::{embed_turn, vector_to_text_literal};
use mike::store::persistence::knowledge_repo::KnowledgePersist as _;

use super::support::{DIM, closed_turn, embedding_stub, service};
use crate::turn_facts::{Fixture, fixture};

const MODEL_A: &str = "model-a";
const MODEL_B: &str = "model-b";

fn on_model(url: &str, model: &str) -> EmbeddingService {
    let svc = service(url);
    svc.apply_setting("embedding.model", &serde_json::json!(model));
    svc
}

async fn chunk_models(f: &Fixture, turn: i64) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT embedding_model FROM memory.operator_turn_chunks WHERE turn_id = $1",
    )
    .bind(turn)
    .fetch_all(f.handle.pool())
    .await?)
}

async fn seed_lesson(f: &Fixture, model: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons
             (project_id, kind_id, text, text_sha256, stage_id, source_id, embedding,
              embedding_model, embedded_at)
         SELECT $1, k.id, 'run the real suite before saying done', 'model-switch-lesson',
                s.id, src.id, $2::text::vector, $3, now()
           FROM memory.lesson_kinds k, memory.lesson_stages s, memory.lesson_sources src
          WHERE s.code = 'long_term' AND src.code = 'operator'
          ORDER BY k.id LIMIT 1
         RETURNING id",
    )
    .bind(f.project_id)
    .bind(vector_to_text_literal(&vec![0.5_f32; DIM]))
    .bind(model)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn seed_other_tables(f: &Fixture, embedder_key: &str, model: &str) -> anyhow::Result<()> {
    let vector = vector_to_text_literal(&vec![0.25_f32; DIM]);
    let pool = f.handle.pool();
    sqlx::query(
        "INSERT INTO memory.semantic_items
             (kind, source_ref, embedder_key, builder_version, effective_at, embedding, text,
              text_chars, vector_source)
         VALUES ('directive', 'memory.dossier_entries:990001', $1, 'semantic-items-v1', now(), $2::text::vector,
                 'x', 1, 'embedded')",
    )
    .bind(embedder_key)
    .bind(&vector)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.session_embeddings
             (session_id, embedding, embedding_model, source, source_updated_at)
         SELECT s.session_uuid, $2::text::vector, $3, 'centroid', now()
           FROM sessions.sessions s WHERE s.id = $1",
    )
    .bind(f.session_id)
    .bind(&vector)
    .bind(model)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.project_embeddings (project_id, embedding, embedding_model, session_count)
         VALUES ($1, $2::text::vector, $3, 1)",
    )
    .bind(f.project_id)
    .bind(&vector)
    .bind(model)
    .execute(pool)
    .await?;
    seed_knowledge(f, model, &vector).await
}

async fn seed_knowledge(f: &Fixture, model: &str, vector: &str) -> anyhow::Result<()> {
    let key = keys_for(model, 1024);
    let pool = f.handle.pool();
    let item: i64 = sqlx::query_scalar(
        "INSERT INTO memory.knowledge_items (kind, source_id) VALUES ('note', 990001) RETURNING id",
    )
    .fetch_one(pool)
    .await?;
    let state: i64 = sqlx::query_scalar(
        "INSERT INTO memory.knowledge_embedding_state
             (item_id, source_kind, source_id, model_key, completed_at)
         VALUES ($1, 'note', 990001, $2, now()) RETURNING id",
    )
    .bind(item)
    .bind(key.current())
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.knowledge_embedding_chunks (state_id, ordinal, body, embedding)
         VALUES ($1, 0, 'note body', $2::text::vector)",
    )
    .bind(state)
    .bind(vector)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn model_switch_detector_reports_every_table_within_one_sweep() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let stub = embedding_stub().await;
    let svc = on_model(&stub.uri(), MODEL_A);
    svc.attach_record_gate();
    let worker = RecordWorker {
        persist: f.handle.clone(),
        embedding: svc.clone(),
        handle: SemanticHandle::default(),
    };
    let mut sweep = RecordLoop::default();
    worker.pass(&mut sweep).await;
    let Some(record_a) = f.handle.knowledge().current_semantic_embedder().await? else {
        anyhow::bail!("no model of record after the first check");
    };
    assert_eq!(record_a.model, MODEL_A);
    assert!(svc.is_available());

    let turn_a = closed_turn(&f, 7101, "first turn on model a", 0).await?;
    embed_turn(&f.handle, &svc, turn_a).await?;
    assert_eq!(chunk_models(&f, turn_a).await?, vec![MODEL_A.to_owned()]);
    let lesson = seed_lesson(&f, MODEL_A).await?;
    seed_other_tables(&f, &record_a.embedder_key, MODEL_A).await?;

    f.handle
        .upsert_setting("embedding.model", &serde_json::json!(MODEL_B))
        .await?;
    svc.apply_setting("embedding.model", &serde_json::json!(MODEL_B));
    assert!(
        !svc.is_available(),
        "the gate stays open across a model change"
    );

    worker.pass(&mut sweep).await;

    let Some(record_b) = f.handle.knowledge().current_semantic_embedder().await? else {
        anyhow::bail!("no model of record after the switch");
    };
    assert_eq!(record_b.model, MODEL_B);
    assert!(svc.is_available());
    let report = worker.handle.load().record.clone();
    let tables: Vec<&str> = report
        .vector_models
        .iter()
        .map(|row| row.table_name.as_str())
        .collect();
    assert_eq!(report.vector_models.len(), 6, "{tables:?}");
    for row in &report.vector_models {
        assert_eq!(row.record_model, MODEL_B);
        assert!(
            row.rows_other_model >= 1,
            "{} reports no rows from the old model: {row:?}",
            row.table_name
        );
    }

    let turn_b = closed_turn(&f, 7102, "second turn after the switch", 60).await?;
    embed_turn(&f.handle, &svc, turn_b).await?;
    assert_eq!(chunk_models(&f, turn_b).await?, vec![MODEL_B.to_owned()]);
    EmbeddingWork::new().repair(&f.handle, &svc).await;
    let lesson_model: Option<String> =
        sqlx::query_scalar("SELECT embedding_model FROM memory.lessons WHERE id = $1")
            .bind(lesson)
            .fetch_one(f.handle.pool())
            .await?;
    assert_eq!(lesson_model.as_deref(), Some(MODEL_B));
    f.db.cleanup().await
}
