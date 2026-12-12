use super::embed_rule;
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

#[tokio::test]
async fn embed_rule_model_changes_during_request_keeps_the_vectors_model() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let embedding = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: server.uri(),
        model: "model-a".to_owned(),
        ..Default::default()
    });
    let during_request = embedding.clone();
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .and(body_partial_json(json!({"model": "model-a"})))
        .respond_with(move |_: &Request| {
            during_request.apply_setting("embedding.model", &json!("model-b"));
            ResponseTemplate::new(200).set_body_json(json!({"data": [{"embedding": [1.0, 0.0]}]}))
        })
        .expect(1)
        .mount(&server)
        .await;

    let embedded = embed_rule(&embedding, "Run the narrow suite").await?;

    assert_eq!(embedding.model_name(), "model-b");
    assert_eq!(embedded.model, "model-a");
    assert_eq!(embedded.vector, vec![1.0, 0.0]);
    server.verify().await;
    Ok(())
}
