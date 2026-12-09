# Architecture Examples

Code examples and configurations referenced by SKILL.md. Sourced from production Rust projects and community consensus (2024-2026).

## Table of Contents

- [Clippy Configuration](#clippy-configuration)
- [Cargo Release Profile](#cargo-release-profile)
- [Tracing Instrumentation](#tracing-instrumentation)
- [Structured Logging](#structured-logging)
- [Clap Derive Configuration](#clap-derive-configuration)
- [Workspace Layout](#workspace-layout)
- [Module Re-exports](#module-re-exports)
- [Lib vs Bin Split](#lib-vs-bin-split)

---

## Clippy Configuration

Configure in `Cargo.toml` (Rust 1.74+). Workspace-level config applies to all crates.

```toml
[lints.clippy]
all = "warn"
pedantic = "warn"
nursery = "warn"
# Cherry-picked restriction lints
unwrap_used = "deny"
expect_used = "deny"
dbg_macro = "deny"
todo = "deny"
print_stdout = "warn"
```

---

## Cargo Release Profile

```toml
[profile.release]
lto = "thin"        # Good balance of compile time vs optimization
strip = true        # Strip debug symbols from binary
codegen-units = 1   # Maximum optimization (slower compile)
panic = "abort"     # Smaller binary, no unwinding

[profile.dev.package."*"]
opt-level = 2       # Optimize dependencies in dev mode (huge speedup)
```

The `dev.package."*"` trick compiles third-party crates with optimizations even in debug builds. Your own code stays unoptimized for fast iteration.

---

## Tracing Instrumentation

The `#[instrument]` attribute creates a span for the function. Use `skip` for large or non-Display arguments, and `fields` for structured context.

```rust
#[instrument(skip(client, body), fields(method = %method, path = %path))]
async fn proxy_request(
    client: &Client,
    method: Method,
    path: String,
    body: Bytes,
) -> Result<Response> {
    info!("Proxying request");
    let response = client.request(method, &path).body(body).send().await?;
    info!(status = %response.status(), "Upstream responded");
    Ok(response)
}
```

Span naming convention: `module.operation` (e.g., `proxy.forward_request`, `store.prune_expired`).

---

## Structured Logging

Always use structured fields. Never interpolate values into the message string.

```rust
// WRONG: values baked into message string, not queryable
info!("Request {} to {} returned {}", id, path, status);

// RIGHT: structured fields, message is the constant label
info!(request_id = %id, path = %path, status = %status, "Request completed");
```

Structured fields enable filtering and aggregation in log analysis tools (Grafana Loki, Datadog, etc.).

### Log Level Guidelines

| Level    | When                              | Example                          |
| -------- | --------------------------------- | -------------------------------- |
| `error!` | Operation failed, needs attention | Database connection lost         |
| `warn!`  | Degraded but functioning          | Retry succeeded after failure    |
| `info!`  | Normal operations worth recording | Server started, request handled  |
| `debug!` | Detailed operational info         | Cache hit/miss, parsed values    |
| `trace!` | Very verbose, development only    | Individual SSE events, raw bytes |

---

## Clap Derive Configuration

The `clap` derive pattern gives you CLI args, env vars, and defaults in a single struct. Validate at startup.

```rust
use clap::Parser;

#[derive(Parser, Debug)]
#[command(name = "my-proxy", about = "Claude API reverse proxy")]
pub struct Config {
    /// Port to listen on
    #[arg(short, long, env = "MIKE_PORT", default_value = "8080")]
    pub port: u16,

    /// Upstream API URL
    #[arg(long, env = "UPSTREAM_URL", default_value = "https://api.anthropic.com")]
    pub upstream_url: String,

    /// Maximum concurrent connections
    #[arg(long, env = "MAX_CONNECTIONS", default_value = "100")]
    pub max_connections: usize,
}
```

Secrets (API keys, tokens) come from env vars only -- never CLI flags (visible in `ps`).

---

## Workspace Layout

Virtual manifest at workspace root. Crates in `crates/` directory.

```
my-project/
  Cargo.toml              # [workspace] virtual manifest
  Cargo.lock              # Committed for binaries
  rust-toolchain.toml     # Pin CI Rust version
  crates/
    my-app/               # Binary crate
      Cargo.toml
      src/
        main.rs           # Thin: parse args, init tracing, call lib
        lib.rs            # Re-exports public modules
    my-core/              # Library crate (split only when justified)
      Cargo.toml
      src/
        lib.rs
```

Centralize dependency versions in workspace manifest:

```toml
[workspace]
members = ["crates/*"]

[workspace.dependencies]
tokio = { version = "1", features = ["full"] }
serde = { version = "1", features = ["derive"] }
```

Then in each crate: `tokio = { workspace = true }`.

---

## Module Re-exports

Use facade re-exports from `lib.rs` so consumers get a flat, stable API even if internal module structure changes.

```rust
// lib.rs -- public API surface
pub use error::ProxyError;
pub use store::models::RequestId;
pub use config::Config;

// Internal modules stay pub(crate)
pub(crate) mod proxy;
pub(crate) mod sse;
pub(crate) mod store;
mod config;
mod error;
```

Consumers write `use my_crate::ProxyError` instead of `use my_crate::error::ProxyError`.

---

## Lib vs Bin Split

`main.rs` is a thin shell. All logic lives in `lib.rs` modules.

```rust
// main.rs -- thin entry point
use anyhow::{Context, Result};
use clap::Parser;
use my_app::{Config, run};

#[tokio::main]
async fn main() -> Result<()> {
    let config = Config::parse();
    tracing_subscriber::fmt::init();
    run(config).await.context("application error")
}
```

Integration tests (`tests/`) can only access `lib.rs` items. Business logic in `main.rs` is untestable from integration tests.
