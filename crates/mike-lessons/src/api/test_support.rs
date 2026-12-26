use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use serde_json::Value;
use tokio::sync::Notify;

use crate::llm::decisions::typed_stub;

struct Gate {
    started: Notify,
    release: Notify,
    calls: AtomicUsize,
    status: StatusCode,
    body: Value,
}

async fn answer(State(gate): State<Arc<Gate>>) -> (StatusCode, Json<Value>) {
    gate.calls.fetch_add(1, Ordering::SeqCst);
    gate.started.notify_one();
    gate.release.notified().await;
    (gate.status, Json(gate.body.clone()))
}

pub(crate) struct BlockedModel {
    pub base: String,
    gate: Arc<Gate>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl BlockedModel {
    pub async fn start(status: u16, body: Value) -> anyhow::Result<Self> {
        let gate = Arc::new(Gate {
            started: Notify::new(),
            release: Notify::new(),
            calls: AtomicUsize::new(0),
            status: StatusCode::from_u16(status)?,
            body,
        });
        let router = Router::new()
            .route(typed_stub::PATH, post(answer))
            .with_state(gate.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let task = tokio::spawn(async move { axum::serve(listener, router).await });
        Ok(Self { base, gate, task })
    }

    pub async fn started(&self) {
        self.gate.started.notified().await;
    }

    pub fn release(&self) {
        self.gate.release.notify_one();
    }

    pub fn calls(&self) -> usize {
        self.gate.calls.load(Ordering::SeqCst)
    }
}

impl Drop for BlockedModel {
    fn drop(&mut self) {
        self.task.abort();
    }
}
