# Error Handling Examples

Code examples for Rust error handling patterns. Read this file when you need
concrete syntax for error types, context enrichment, or HTTP error mapping.

---

## Error Hierarchy with thiserror

Per-domain error enum. Each module owns its error type. Use `#[from]` for
auto-conversion from child error types, `#[source]` when you want to wrap
without auto-conversion.

```rust
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ProxyError {
    #[error("upstream connection failed: {0}")]
    UpstreamConnect(#[source] reqwest::Error),

    #[error("request body too large: {size} bytes (max {max})")]
    BodyTooLarge { size: usize, max: usize },

    #[error("request body read failed: {0}")]
    BodyRead(String),

    #[error("store error: {0}")]
    Store(#[from] StoreError),  // enables ? auto-conversion from StoreError

    #[error("internal: {0}")]
    Internal(String),
}
```

Key points:

- `#[from]` on `Store` generates a `From<StoreError>` impl, so `?` converts automatically
- `#[source]` on `UpstreamConnect` preserves the error chain without auto-conversion
- Structured fields (`BodyTooLarge`) carry diagnostic data without string formatting

---

## Context Enrichment with anyhow

Use `.context()` or `.with_context()` in binary/application code to add
human-readable context to errors as they propagate up the call stack.

```rust
use anyhow::Context;

let listener = TcpListener::bind(&addr)
    .await
    .with_context(|| format!("failed to bind to {addr}"))?;
```

Output: `failed to bind to 127.0.0.1:8080: Address already in use (os error 48)`.

Use `.context("static message")` when no formatting is needed. Use
`.with_context(|| ...)` when the message requires allocation or formatting --
the closure is only called on error.

```rust
let config = std::fs::read_to_string(&path)
    .context("failed to read config file")?;

let parsed: Config = toml::from_str(&config)
    .with_context(|| format!("failed to parse {}", path.display()))?;
```

---

## IntoResponse for HTTP Error Mapping

Implement `IntoResponse` on your thiserror enum to map domain errors to
HTTP status codes. This lets axum handlers return `Result<T, ProxyError>`
directly.

```rust
impl IntoResponse for ProxyError {
    fn into_response(self) -> Response {
        let (status, msg) = match &self {
            ProxyError::UpstreamConnect(_) => (StatusCode::BAD_GATEWAY, "upstream unreachable"),
            ProxyError::BodyTooLarge { .. } => (StatusCode::PAYLOAD_TOO_LARGE, "body too large"),
            ProxyError::BodyRead(_) => (StatusCode::BAD_REQUEST, "body read failed"),
            ProxyError::Store(_) => (StatusCode::INTERNAL_SERVER_ERROR, "store error"),
            ProxyError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
        };
        tracing::error!(error = %self, "proxy error");
        (status, Json(json!({ "error": msg }))).into_response()
    }
}
```

Key points:

- Match arms map each variant to a specific HTTP status code
- Log the full error (with source chain via `%self`) before returning the response
- Return a sanitized message to the client -- never expose internal details
- The `Json(json!({ ... }))` wrapper produces a JSON error body
