use super::*;

fn enabled() -> EmbeddingConfig {
    EmbeddingConfig {
        enabled: true,
        url: "http://127.0.0.1:1".to_owned(),
        model: "model-a".to_owned(),
        ..Default::default()
    }
}

fn record_for(config: &EmbeddingConfig, dim: usize) -> VerifiedRecord {
    VerifiedRecord {
        record_id: 7,
        model: config.model.clone(),
        url: config.url.clone(),
        chunk_max_chars: config.chunk_max_chars,
        dim,
    }
}

#[tokio::test]
async fn embed_returns_off_record_when_gate_closed() {
    let svc = EmbeddingService::new(&enabled());
    svc.attach_record_gate();
    svc.record_refused("canaries disagree with model-a".to_owned());
    assert!(!svc.is_available());
    match svc.embed("hello").await {
        Err(EmbedError::OffRecord(reason)) => assert!(reason.contains("canaries"), "{reason}"),
        other => panic!("expected EmbedError::OffRecord, got {other:?}"),
    }
    match svc
        .embed_documents_checked(&["x".to_owned()], |_| true)
        .await
    {
        Err(EmbedError::OffRecord(_)) => {}
        other => panic!("expected EmbedError::OffRecord, got {other:?}"),
    }
}

#[tokio::test]
async fn embed_returns_off_record_while_gate_unchecked() {
    let svc = EmbeddingService::new(&enabled());
    svc.attach_record_gate();
    assert!(!svc.is_available());
    assert!(matches!(
        svc.embed_query("hello").await,
        Err(EmbedError::OffRecord(_))
    ));
}

#[test]
fn is_available_false_after_model_setting_changes_until_verified() {
    let config = enabled();
    let svc = EmbeddingService::new(&config);
    svc.attach_record_gate();
    svc.record_verified(record_for(&config, 1024));
    assert!(svc.is_available());
    assert_eq!(svc.dim(), 1024);

    assert!(svc.apply_setting("embedding.model", &serde_json::json!("model-b")));
    assert!(!svc.is_available());
    assert!(matches!(svc.record_status(), RecordStatus::Stale(_)));
    assert_eq!(svc.dim(), DEFAULT_DIM);

    svc.record_verified(record_for(&svc.current_config(), 768));
    assert!(svc.is_available());
}

#[test]
fn unattached_gate_keeps_enabled_service_available() {
    let svc = EmbeddingService::new(&enabled());
    assert!(svc.is_available());
    assert_eq!(svc.record_status(), RecordStatus::Unattached);
}

#[test]
fn attach_record_gate_does_not_reset_a_verified_record() {
    let config = enabled();
    let svc = EmbeddingService::new(&config);
    svc.attach_record_gate();
    svc.record_verified(record_for(&config, 768));
    svc.attach_record_gate();
    assert!(svc.is_available());
}
