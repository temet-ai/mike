# Test Code Examples

## Table of Contents

- [Unit Test with anyhow::Result](#unit-test-with-anhyhowresult)
- [Property-Based Test: Body Roundtrip](#property-based-test-body-roundtrip)
- [Snapshot Test with insta](#snapshot-test-with-insta)
- [Async Test with start_paused](#async-test-with-start_paused)
- [wiremock SSE Responder Helper](#wiremock-sse-responder-helper)
- [Raw TCP Mock for Mid-Stream Scenarios](#raw-tcp-mock-for-mid-stream-scenarios)
- [DI Constructor Injection](#di-constructor-injection)

---

## Unit Test with anyhow::Result

Colocated in `src/` alongside the code under test. Returns `anyhow::Result` instead of using `unwrap()` for clear failure messages.

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_event_valid_message_start() -> anyhow::Result<()> {
        let event = parse_event("event: message_start\ndata: {}\n\n")?;
        assert_eq!(event.event_type, "message_start");
        Ok(())
    }

    #[test]
    fn parse_event_missing_data_returns_error() {
        let result = parse_event("event: message_start\n\n");
        assert!(result.is_err());
    }
}
```

Key points:

- Name follows `{what}_{condition}_{expected}` convention
- `?` propagates errors with full context instead of panicking
- Always include at least one error-path test per `Result`-returning function

---

## Property-Based Test: Body Roundtrip

Uses proptest to verify that arbitrary byte sequences survive processing unchanged. Automatic shrinking finds the minimal failing input.

```rust
use proptest::prelude::*;

proptest! {
    #[test]
    fn body_bytes_survive_roundtrip(body in vec(any::<u8>(), 0..10_000)) {
        let processed = process_body(&body);
        prop_assert_eq!(sha256(&processed), sha256(&body));
    }

    #[test]
    fn headers_survive_roundtrip(
        name in "[a-z][a-z0-9-]{0,30}",
        value in "[\\x20-\\x7E]{1,100}",
    ) {
        let header = format!("{name}: {value}");
        let parsed = parse_header(&header)?;
        prop_assert_eq!(parsed.name, name);
        prop_assert_eq!(parsed.value, value);
    }
}
```

---

## Snapshot Test with insta

Pin exact output for serialization, error messages, or API shapes.
```rust
use insta::assert_yaml_snapshot;

#[test]
fn api_stats_response_shape() {
    let stats = compute_stats(&sample_store());
    assert_yaml_snapshot!(stats);
}

#[test]
fn error_message_formatting() {
    let err = ProxyError::Upstream {
        status: 429,
        body: "rate limited".into(),
    };
    assert_yaml_snapshot!(format!("{err}"));
}
```

Snapshot files are stored in `snapshots/` next to the test file.
---

## Async Test with start_paused

Use `start_paused = true` to test time-dependent logic without real delays. `tokio::time::advance()` resolves instantly.

```rust
#[tokio::test(start_paused = true)]
async fn pruner_runs_at_interval() -> anyhow::Result<()> {
    let store = Arc::new(RequestStore::new(100));

    // Add entries that will expire
    store.insert(sample_request()).await;
    assert_eq!(store.len().await, 1);

    // Advance past the prune interval (60s)
    tokio::time::advance(Duration::from_secs(61)).await;

    // Pruner should have removed expired entries
    assert_eq!(store.len().await, 0);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn request_timeout_returns_504() -> anyhow::Result<()> {
    let mock = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(900)))
        .mount(&mock)
        .await;

    let client = build_client(Duration::from_secs(600));
    let result = client.get(mock.uri()).send().await;

    assert!(result.is_err());
    Ok(())
}
```

---

## wiremock SSE Responder Helper

Builds a properly formatted SSE response for wiremock. Used in streaming integration tests.

```rust
fn sse_response(events: &[(&str, &str)]) -> ResponseTemplate {
    let mut body = String::new();
    for (event_type, data) in events {
        body.push_str(&format!("event: {event_type}\ndata: {data}\n\n"));
    }
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/event-stream")
        .set_body_string(body)
}

// Usage in a test:
#[tokio::test]
async fn sse_streaming_passthrough() -> anyhow::Result<()> {
    let mock = MockServer::start().await;

    let events = vec![
        ("message_start", r#"{"type":"message_start"}"#),
        ("content_block_start", r#"{"type":"content_block_start"}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","delta":{"text":"Hello"}}"#),
        ("content_block_stop", r#"{"type":"content_block_stop"}"#),
        ("message_stop", r#"{"type":"message_stop"}"#),
    ];

    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(sse_response(&events))
        .mount(&mock)
        .await;

    let proxy = start_proxy(&mock.uri()).await?;
    let response = post_streaming(&proxy.uri, sample_request_body()).await?;

    assert_eq!(response.content_type(), "text/event-stream");
    assert_eq!(response.events().len(), events.len());
    Ok(())
}
```

---

## Raw TCP Mock for Mid-Stream Scenarios

For scenarios wiremock cannot handle: mid-stream drops, partial writes, controlled timing between events. Writes raw HTTP bytes over TCP.

```rust
use tokio::net::TcpListener;
use tokio::io::AsyncWriteExt;

async fn raw_sse_mock(
    events: Vec<(String, String, Duration)>,
) -> anyhow::Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 4096];
        let _ = sock.read(&mut buf).await;

        sock.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n",
        )
        .await?;

        // Write events with controlled timing
        for (event_type, data, delay) in &events {
            tokio::time::sleep(*delay).await;
            if sock
                .write_all(
                    format!("event: {event_type}\ndata: {data}\n\n").as_bytes(),
                )
                .await
                .is_err()
            {
                break;
            }
        }
        anyhow::Ok(())
    });

    Ok(addr)
}

async fn dropping_mock(events_before_drop: usize) -> anyhow::Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 4096];
        let _ = sock.read(&mut buf).await;

        sock.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n",
        )
        .await?;

        for i in 0..events_before_drop {
            let msg = format!("event: content_block_delta\ndata: {{\"idx\":{i}}}\n\n");
            sock.write_all(msg.as_bytes()).await?;
        }
        drop(sock);
        anyhow::Ok(())
    });

    Ok(addr)
}
```

---

## DI Constructor Injection

Concrete types first. Introduce a trait only when you have a second implementation (typically a test double).

```rust
// Phase 1: Concrete type, no trait needed yet
pub(crate) struct OrderService {
    db: PgPool,
}

impl OrderService {
    pub(crate) fn new(db: PgPool) -> Self {
        Self { db }
    }
}

// Phase 2: Second implementation needed (test double) -- now add a trait
pub(crate) trait OrderRepository: Send + Sync {
    async fn find(&self, id: OrderId) -> anyhow::Result<Option<Order>>;
    async fn save(&self, order: &Order) -> anyhow::Result<()>;
}

pub(crate) struct OrderService<R: OrderRepository> {
    repo: R,
}

impl<R: OrderRepository> OrderService<R> {
    pub(crate) fn new(repo: R) -> Self {
        Self { repo }
    }
}

// Production: PgOrderRepository implements OrderRepository
// Tests: InMemoryOrderRepository implements OrderRepository
struct InMemoryOrderRepository {
    orders: std::sync::Mutex<HashMap<OrderId, Order>>,
}

impl OrderRepository for InMemoryOrderRepository {
    async fn find(&self, id: OrderId) -> anyhow::Result<Option<Order>> {
        let orders = self.orders.lock().map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(orders.get(&id).cloned())
    }

    async fn save(&self, order: &Order) -> anyhow::Result<()> {
        let mut orders = self.orders.lock().map_err(|e| anyhow::anyhow!("{e}"))?;
        orders.insert(order.id, order.clone());
        Ok(())
    }
}
```

The in-memory fake is preferable to a mock because it exercises real logic (insert/lookup) rather than just recording calls.
