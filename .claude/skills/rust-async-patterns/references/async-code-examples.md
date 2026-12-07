# Async Rust Code Examples

Concrete patterns for async Rust with tokio. Each example shows the wrong approach and the correct alternative.

## Table of Contents

- [Lock Discipline](#lock-discipline)
- [Cancel-Safe select!](#cancel-safe-select)
- [Channel Tee for SSE Fan-Out](#channel-tee-for-sse-fan-out)
- [CancellationToken Shutdown](#cancellationtoken-shutdown)
- [Structured Concurrency with JoinSet](#structured-concurrency-with-joinset)

---

## Lock Discipline

The lock guard's destructor runs at drop. If you hold it across an `.await`, the lock stays held for the entire I/O wait, starving other tasks on the same runtime.

```rust
// WRONG: lock held across await -- starves other tasks
async fn process(state: Arc<RwLock<Store>>) {
    let mut store = state.write().await;
    let data = fetch_remote().await;  // Lock held during network I/O!
    store.insert(data);
}

// RIGHT: do I/O first, then acquire lock briefly
async fn process(state: Arc<RwLock<Store>>) {
    let data = fetch_remote().await;
    let mut store = state.write().await;
    store.insert(data);
    // Lock dropped here at end of scope
}
```

When you need to read-then-write, clone the read data out and drop the guard before the write:

```rust
async fn update(state: Arc<RwLock<HashMap<String, Value>>>) {
    let current = {
        let guard = state.read().await;
        guard.get("key").cloned()
    }; // Read guard dropped here

    let updated = transform(current).await;

    let mut guard = state.write().await;
    guard.insert("key".into(), updated);
}
```

## Cancel-Safe select!

`select!` drops the losing branch's future. If that future had done partial work (partial read, partial send), that work is lost silently.

```rust
// WRONG: mpsc::Sender::send() is NOT cancel-safe
// If the timeout wins, the message is lost mid-send
tokio::select! {
    _ = tx.send(msg) => { /* sent */ }
    _ = tokio::time::sleep(timeout) => { /* timed out */ }
}

// RIGHT: try_send is synchronous -- completes instantly or fails
match tx.try_send(msg) {
    Ok(()) => { /* sent */ }
    Err(TrySendError::Full(_)) => { /* channel full, apply backpressure */ }
    Err(TrySendError::Closed(_)) => { /* receiver dropped */ }
}
```

Safe operations inside `select!`:

```rust
tokio::select! {
    // All of these are cancel-safe
    msg = rx.recv() => { /* mpsc::Receiver::recv is cancel-safe */ }
    _ = token.cancelled() => { /* CancellationToken is cancel-safe */ }
    result = oneshot_rx => { /* oneshot::Receiver is cancel-safe */ }
}
```

## Channel Tee for SSE Fan-Out

Use `broadcast::channel` when multiple consumers need the same SSE event stream. Each receiver gets an independent copy with backpressure.

```rust
use tokio::sync::broadcast;

struct SseTee {
    tx: broadcast::Sender<SseEvent>,
}

impl SseTee {
    fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity);
        Self { tx }
    }

    /// Subscribe a new consumer. Each gets independent backpressure.
    fn subscribe(&self) -> broadcast::Receiver<SseEvent> {
        self.tx.subscribe()
    }

    /// Fan-out: send to all subscribers. Slow receivers that fall behind
    /// get a Lagged error and can decide how to recover.
    fn send(&self, event: SseEvent) -> Result<usize, broadcast::error::SendError<SseEvent>> {
        self.tx.send(event)
    }
}
```

For the consumer side, handle the `Lagged` case explicitly:

```rust
async fn consume_events(mut rx: broadcast::Receiver<SseEvent>) {
    loop {
        match rx.recv().await {
            Ok(event) => process(event),
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tracing::warn!("consumer fell behind by {n} events");
                // Continue -- next recv() gets the oldest buffered event
            }
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}
```

## CancellationToken Shutdown

`CancellationToken` from `tokio_util` provides cooperative, hierarchical cancellation. Child tokens cancel when their parent does.

```rust
use tokio_util::sync::CancellationToken;

async fn run_server(token: CancellationToken) -> anyhow::Result<()> {
    let listener = TcpListener::bind("0.0.0.0:8080").await?;

    loop {
        tokio::select! {
            accept = listener.accept() => {
                let (stream, _addr) = accept?;
                let child_token = token.child_token();
                tokio::spawn(handle_connection(stream, child_token));
            }
            _ = token.cancelled() => {
                tracing::info!("shutdown signal received");
                break;
            }
        }
    }
    Ok(())
}

// In main: wire to OS signal
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let token = CancellationToken::new();
    let server_token = token.clone();

    tokio::spawn(async move {
        tokio::signal::ctrl_c().await.ok();
        token.cancel();
    });

    run_server(server_token).await
}
```

## Structured Concurrency with JoinSet

`JoinSet` owns a collection of spawned tasks and lets you await all of them, handling results as they complete.

```rust
use tokio::task::JoinSet;

async fn fetch_all(urls: Vec<String>) -> Vec<Result<Response, Error>> {
    let mut set = JoinSet::new();

    for url in urls {
        set.spawn(async move { fetch(url).await });
    }

    let mut results = Vec::new();
    while let Some(result) = set.join_next().await {
        match result {
            Ok(inner) => results.push(inner),
            Err(join_err) => {
                // Task panicked or was cancelled
                tracing::error!("task failed: {join_err}");
            }
        }
    }
    results
}
```

When the `JoinSet` is dropped, all its tasks are cancelled. This gives you automatic cleanup on early return or error, which is the core benefit of structured concurrency.
