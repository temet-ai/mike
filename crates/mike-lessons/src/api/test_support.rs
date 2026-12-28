use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::Value;
use tokio::sync::{Notify, Semaphore};

use crate::llm::decisions::typed_stub;

struct Gate {
    started: Notify,
    release: Notify,
    probed: Semaphore,
    loaded: Semaphore,
    calls: AtomicUsize,
    open: AtomicUsize,
    most_open: AtomicUsize,
    status: StatusCode,
    body: Value,
}

async fn answer(State(gate): State<Arc<Gate>>) -> (StatusCode, Json<Value>) {
    gate.calls.fetch_add(1, Ordering::SeqCst);
    let open = gate.open.fetch_add(1, Ordering::SeqCst) + 1;
    gate.most_open.fetch_max(open, Ordering::SeqCst);
    gate.started.notify_one();
    gate.release.notified().await;
    gate.open.fetch_sub(1, Ordering::SeqCst);
    (gate.status, Json(gate.body.clone()))
}

async fn loaded(State(gate): State<Arc<Gate>>) -> StatusCode {
    gate.probed.add_permits(1);
    match gate.loaded.acquire().await {
        Ok(_) => StatusCode::OK,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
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
            probed: Semaphore::new(0),
            loaded: Semaphore::new(0),
            calls: AtomicUsize::new(0),
            open: AtomicUsize::new(0),
            most_open: AtomicUsize::new(0),
            status: StatusCode::from_u16(status)?,
            body,
        });
        let router = Router::new()
            .route(typed_stub::PATH, post(answer))
            .route(typed_stub::LOADED_PATH, get(loaded))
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

    pub async fn probed_by(&self, callers: u32) -> anyhow::Result<()> {
        self.gate.probed.acquire_many(callers).await?.forget();
        Ok(())
    }

    pub fn load(&self) {
        self.gate.loaded.add_permits(1);
    }

    pub fn most_at_once(&self) -> usize {
        self.gate.most_open.load(Ordering::SeqCst)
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
