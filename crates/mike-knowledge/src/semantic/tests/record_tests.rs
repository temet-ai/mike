use crate::analysis::embeddings::{EmbedError, EmbeddingConfig, EmbeddingService, RecordStatus};
use crate::semantic::SemanticHandle;
use crate::semantic::check::{
    Adoption, MODEL_SETTING, OffRecordReason, RecordCheck, adopt_record, check_record, insert_seen,
    read_adopted,
};
use crate::semantic::embedder::{CanaryVectors, canary_texts};
use crate::semantic::record::RecordWorker;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn stub(shape: fn(usize) -> Vec<f32>) -> MockServer {
    let server = MockServer::start().await;
    let data: Vec<serde_json::Value> = (0..8)
        .map(|i| serde_json::json!({ "embedding": shape(i) }))
        .collect();
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "data": data })))
        .mount(&server)
        .await;
    server
}

fn first_vectors(i: usize) -> Vec<f32> {
    vec![1.0, i as f32, 0.0, 0.0]
}

fn other_vectors(i: usize) -> Vec<f32> {
    vec![0.0, 0.0, 1.0, i as f32 + 1.0]
}

fn service(server: &MockServer, model: &str) -> EmbeddingService {
    EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: server.uri(),
        model: model.to_owned(),
        ..Default::default()
    })
}

async fn record_model(persist: &PersistHandle) -> anyhow::Result<(i64, String)> {
    let Some(row) = persist.knowledge().current_semantic_embedder().await? else {
        anyhow::bail!("no model of record");
    };
    Ok((row.id, row.model))
}

async fn seed_record(persist: &PersistHandle, model: &str) -> anyhow::Result<(i64, String)> {
    let first = stub(first_vectors).await;
    let (_, checked) = check_record(persist, &service(&first, model)).await?;
    assert!(matches!(checked, RecordCheck::Adopted(_)), "{checked:?}");
    record_model(persist).await
}

#[tokio::test]
async fn adoption_replaced_before_readback_refuses_the_other_endpoints_record() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let first_persist = db.persist().await?;
    let other_persist = db.persist().await?;
    let first_server = stub(first_vectors).await;
    let other_server = stub(other_vectors).await;
    let first_embedding = service(&first_server, "same-model");
    let other_embedding = service(&other_server, "same-model");
    first_embedding.attach_record_gate();
    other_embedding.attach_record_gate();

    let (config, vectors) = first_embedding.embed_canaries(&canary_texts()).await?;
    let first_id = insert_seen(
        &first_persist,
        &config,
        &CanaryVectors::new(vectors),
        chrono::Utc::now() - chrono::Duration::seconds(1),
        Adoption::Explicit,
    )
    .await?;
    let (_, other_record) = adopt_record(&other_persist, &other_embedding).await?;
    assert_ne!(first_id, other_record.id);
    assert_eq!(config.model, other_record.model);
    assert_eq!(other_record.dim, 4);
    assert!(matches!(
        read_adopted(&first_persist, first_id).await,
        Err(crate::semantic::SemanticError::OffRecord(_))
    ));

    let first_worker = RecordWorker {
        persist: first_persist,
        embedding: first_embedding.clone(),
        handle: SemanticHandle::default(),
    };
    let other_worker = RecordWorker {
        persist: other_persist,
        embedding: other_embedding.clone(),
        handle: SemanticHandle::default(),
    };
    other_worker.check().await;
    first_worker.check().await;
    assert!(matches!(
        other_embedding.record_status(),
        RecordStatus::Verified(record) if record.record_id == other_record.id
    ));
    assert!(other_embedding.is_available());
    assert!(!first_embedding.is_available());
    assert!(matches!(
        first_embedding.embed_documents(&["x".to_owned()]).await,
        Err(EmbedError::OffRecord(_))
    ));
    assert_eq!(
        record_model(&first_worker.persist).await?.0,
        other_record.id
    );
    db.cleanup().await
}

#[tokio::test]
async fn check_record_same_model_other_vectors_keeps_record_and_closes_gate() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let before = seed_record(&persist, "model-a").await?;

    let other = stub(other_vectors).await;
    let embedding = service(&other, "model-a");
    embedding.attach_record_gate();
    let worker = RecordWorker {
        persist: persist.clone(),
        embedding: embedding.clone(),
        handle: SemanticHandle::default(),
    };
    worker.check().await;

    assert_eq!(record_model(&persist).await?, before);
    assert!(matches!(
        embedding.record_status(),
        RecordStatus::OffRecord { .. }
    ));
    assert!(!embedding.is_available());
    assert!(matches!(
        embedding.embed_documents(&["x".to_owned()]).await,
        Err(EmbedError::OffRecord(_))
    ));
    let (_, checked) = check_record(&persist, &embedding).await?;
    assert!(
        matches!(
            checked,
            RecordCheck::OffRecord {
                reason: OffRecordReason::SameModelOtherVectors { .. },
                ..
            }
        ),
        "{checked:?}"
    );
    assert_eq!(
        worker.handle.load().record.outcome.as_deref(),
        Some("off_record")
    );
    db.cleanup().await
}

#[tokio::test]
async fn check_record_model_is_stored_setting_adopts_new_record() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let (old_id, _) = seed_record(&persist, "model-a").await?;
    persist
        .upsert_setting(MODEL_SETTING, &serde_json::json!("model-b"))
        .await?;

    let other = stub(other_vectors).await;
    let embedding = service(&other, "model-b");
    embedding.attach_record_gate();
    let worker = RecordWorker {
        persist: persist.clone(),
        embedding: embedding.clone(),
        handle: SemanticHandle::default(),
    };
    worker.check().await;

    let (new_id, model) = record_model(&persist).await?;
    assert_ne!(new_id, old_id);
    assert_eq!(model, "model-b");
    assert!(embedding.is_available());
    assert_eq!(
        worker.handle.load().record.outcome.as_deref(),
        Some("adopted")
    );
    let retired = persist.knowledge().list_semantic_embedders().await?;
    assert!(
        retired
            .iter()
            .any(|row| row.id == old_id && row.status == "retired")
    );
    db.cleanup().await
}

#[tokio::test]
async fn check_record_model_not_stored_setting_keeps_record() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let before = seed_record(&persist, "model-a").await?;
    persist
        .upsert_setting(MODEL_SETTING, &serde_json::json!("model-a"))
        .await?;

    let other = stub(other_vectors).await;
    let embedding = service(&other, "model-b");
    let (_, checked) = check_record(&persist, &embedding).await?;

    assert!(
        matches!(
            checked,
            RecordCheck::OffRecord {
                reason: OffRecordReason::NotStoredSetting { .. },
                ..
            }
        ),
        "{checked:?}"
    );
    assert_eq!(record_model(&persist).await?, before);
    db.cleanup().await
}

#[tokio::test]
async fn check_record_verified_fills_knowledge_model_keys() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    seed_record(&persist, "model-a").await?;
    let rows = persist.knowledge().vector_model_rows().await?;
    assert_eq!(rows.len(), 6, "{rows:?}");
    assert!(rows.iter().all(|row| row.record_model == "model-a"));
    let pool = sqlx::PgPool::connect(&db.database_url).await?;
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT unnest(knowledge_model_keys) FROM memory.semantic_embedders WHERE status = 'current'",
    )
    .fetch_all(&pool)
    .await?;
    assert!(!keys.is_empty());
    pool.close().await;
    db.cleanup().await
}
