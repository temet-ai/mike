use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::embed_worker::knowledge_tests::vector;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

pub(crate) struct MockEmbedder {
    pub service: EmbeddingService,
    pub peak: Arc<AtomicUsize>,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Drop for MockEmbedder {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[derive(serde::Deserialize)]
struct Batch {
    input: Vec<serde_json::Value>,
}

pub(crate) async fn serve() -> anyhow::Result<MockEmbedder> {
    use axum::{Json, Router, routing::post};
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let observed = peak.clone();
    let mock = Router::new().route(
        "/embeddings",
        post(move |Json(req): Json<Batch>| {
            let active = active.clone();
            let observed = observed.clone();
            async move {
                observed.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::task::yield_now().await;
                let data = req
                    .input
                    .iter()
                    .map(|_| json!({"embedding":vector()}))
                    .collect::<Vec<_>>();
                active.fetch_sub(1, Ordering::SeqCst);
                Json(json!({"data":data}))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let service = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: format!("http://{}", listener.local_addr()?),
        model: "test-model".into(),
        chunk_max_chars: 80,
        allow_remote: false,
    });
    let server = tokio::spawn(async move { axum::serve(listener, mock).await });

    Ok(MockEmbedder {
        service,
        peak,
        server,
    })
}
