---
name: rust-error-handling
description: "Guides Rust error handling architecture using thiserror and anyhow. Use when writing error types, choosing between Result/Option/panic, adding context to errors, mapping errors to HTTP status codes, or designing error hierarchies. Covers thiserror, anyhow, error enums, IntoResponse, context enrichment."
---

# Rust Error Handling

## Overview

Guides error handling design in Rust codebases using thiserror for typed domain errors and anyhow for application-level context. Applies to error type definitions, propagation strategy, HTTP error mapping, and the Result/Option/panic decision.

## Table of Contents

- [When to Use Which Crate](#when-to-use-which-crate)
- [Error Hierarchy Design](#error-hierarchy-design)
- [Result vs Option vs Panic](#result-vs-option-vs-panic)
- [Context Enrichment](#context-enrichment)
- [HTTP Error Mapping](#http-error-mapping)
- [Anti-Patterns](#anti-patterns)

## When to Use Which Crate

| Context                      | Crate       | Why                                            |
| ---------------------------- | ----------- | ---------------------------------------------- |
| Library / domain error types | `thiserror` | Consumers need to `match` on variants          |
| Binary / `main.rs`           | `anyhow`    | `.context()`, backtraces, no one matches on it |
| HTTP handler errors          | `thiserror` | Must map to specific status codes              |
| Internal plumbing            | `anyhow`    | Errors are logged, not exposed to callers      |

The split is about who consumes the error. If callers match on it, use thiserror. If it only gets logged or displayed, use anyhow.

## Error Hierarchy Design

Each domain module owns its own error enum. Keep enums focused -- a `ProxyError` for proxy concerns, a `StoreError` for storage concerns, and so on.

**`#[from]` vs `#[source]`:**

- `#[from]` generates a `From<ChildError>` impl so `?` converts automatically. Use when the child error maps one-to-one to a variant.
- `#[source]` preserves the error chain without auto-conversion. Use when you need to wrap with additional context or when multiple variants could originate from the same child type.

**Structured fields over string formatting:** Prefer `BodyTooLarge { size: usize, max: usize }` over `BodyTooLarge(String)`. Structured fields carry diagnostic data without forcing callers to parse strings.

**Compose, don't flatten:** Higher-level enums wrap lower-level ones via `#[from]`. This preserves the full error chain and lets each layer add its own context.

See `references/error-handling-examples.md` for a complete error enum with `#[from]` and `#[source]` usage.

## Result vs Option vs Panic

- **`Result<T, E>`** -- operation can fail; caller must handle. This is the default for any fallible operation.
- **`Option<T>`** -- value might not exist; this is normal, not an error. Use for lookups, optional fields, search results.
- **`panic!`** -- programmer bug or unrecoverable invariant violation. Never use for expected runtime conditions. Includes `unwrap()`, `expect()`, array index out of bounds.

If you are unsure, use `Result`. Converting from `Option` to `Result` later is easy (`.ok_or()` / `.ok_or_else()`), but panic recovery is not.

## Context Enrichment

Use `.context()` and `.with_context()` from anyhow to annotate errors as they propagate. Each layer should answer "what was I trying to do when this failed?"

```rust
let listener = TcpListener::bind(&addr)
    .await
    .with_context(|| format!("failed to bind to {addr}"))?;
```

This produces: `failed to bind to 127.0.0.1:8080: Address already in use (os error 48)`.

Use `.context("static string")` for fixed messages. Use `.with_context(|| ...)` when the message needs formatting -- the closure only runs on error, avoiding unnecessary allocation on the happy path.

See `references/error-handling-examples.md` for more context enrichment patterns.

## HTTP Error Mapping

Implement `IntoResponse` on your thiserror enum to let axum handlers return `Result<T, YourError>` directly. Each match arm maps a variant to an HTTP status code and a sanitized client-facing message.

Guidelines:

- Log the full error (with source chain) before returning the response
- Return sanitized messages to the client -- never expose internal error details, stack traces, or source chains
- Use structured JSON error bodies: `{"error": "human-readable message"}`
- Map upstream failures to 502, client input errors to 4xx, internal bugs to 500
- Forward upstream 429/529 status codes verbatim when the proxy should not retry

See `references/error-handling-examples.md` for a complete `IntoResponse` implementation.

## Anti-Patterns

**One giant error enum for the whole app.** A single `AppError` with 30 variants that every module uses. This couples unrelated domains, makes match arms exhausting, and prevents meaningful HTTP status mapping. Split into per-domain enums and compose them.

**`Box<dyn Error>` everywhere.** Erases type information so callers cannot match on specific failures. Use thiserror enums for domain boundaries and anyhow only in application/binary code where no one matches.

**Stringly-typed errors.** `Err("something went wrong".to_string())` or `Err(format!("failed: {e}"))` discards the error chain, prevents programmatic handling, and makes debugging harder. Use typed enums with `#[source]` to preserve the chain.

**Swallowing errors silently.** `let _ = fallible_call();` or `if let Ok(v) = ... { }` without handling the error path. At minimum, log at debug/warn level. Prefer propagating with `?`.

**Using `unwrap()`/`expect()` in library code.** These panic on failure, crashing the entire application. The workspace clippy flags deny both (`.cargo/config.toml`); use `?`, `let … else`, or a typed error.
