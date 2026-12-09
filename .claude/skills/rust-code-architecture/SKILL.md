---
name: rust-code-architecture
description: "Guides Rust project architecture, module organization, and code quality practices. Use when structuring a new Rust project, deciding lib vs bin split, organizing modules, configuring clippy, managing dependencies, writing documentation, or applying DRY principles. Covers workspace layout, visibility defaults, cargo profiles, tracing, release engineering."
---

# Rust Code Architecture

## Overview

Provides architectural guidance for structuring Rust projects: module layout, visibility, workspace design, linting, dependencies, observability, and release engineering. Apply these patterns when creating new crates, reorganizing existing code, or reviewing project structure decisions.

## Table of Contents

- [Lib vs Bin Split](#lib-vs-bin-split)
- [Domain-Oriented Modules](#domain-oriented-modules)
- [Visibility Defaults](#visibility-defaults)
- [Workspace Patterns](#workspace-patterns)
- [DRY Principles](#dry-principles)
- [Clippy and Linting](#clippy-and-linting)
- [Documentation Practices](#documentation-practices)
- [Dependency Management](#dependency-management)
- [Configuration and Profiles](#configuration-and-profiles)
- [Observability](#observability)
- [Anti-Patterns](#anti-patterns)

## Lib vs Bin Split

Separate library logic (`lib.rs`) from binary entry point (`main.rs`). The binary is a thin shell: parse args, init tracing, call into the library.

**Why testability.** Integration tests (`tests/` directory) can only access `lib.rs` items. Business logic in `main.rs` is unreachable from integration tests. This split also enables multiple binaries sharing one library crate.

Keep `main.rs` a thin wiring shell; logic belongs in library modules.

See `references/architecture-examples.md` -- "Lib vs Bin Split" for the concrete pattern.

## Domain-Oriented Modules

Organize by domain concept (`proxy/`, `sse/`, `store/`), not by architectural layer (`services/`, `repos/`, `models/`).

When you modify SSE handling, everything related lives in `sse/`. Layer-based organization scatters related code across directories and forces you to touch three places for every change.

Each domain module gets its own `mod.rs` (or named file) that re-exports the public items. Keep internal helpers private. A module should be cohesive enough that you can describe its purpose in one sentence.

### When to split a module into submodules

Split by responsibility; `scripts/lint-rust` enforces the limits in AGENTS.md (files ≤ 500 lines, functions ≤ 100).

## Visibility Defaults

Start at `pub(super)`, widen to `pub(crate)` when a sibling needs it, and to `pub` only when another crate needs the item. This keeps the public API surface small and makes refactoring safe.

Use facade re-exports from `lib.rs` for types that consumers need. Consumers write `use my_crate::ProxyError` instead of reaching into `use my_crate::error::ProxyError`. Internal module structure can then change without breaking dependents.

Avoid `pub` on everything "just in case" -- it creates accidental API surface that you cannot remove without a breaking change. Avoid glob re-exports (`pub use module::*`), which make it unclear where types originate.

See `references/architecture-examples.md` -- "Module Re-exports" for the pattern.

## Workspace Patterns

Use a virtual workspace manifest (`[workspace]` in root `Cargo.toml`, no `[package]`). Place crates in a `crates/` directory. Centralize dependency versions with `[workspace.dependencies]` so all crates share the same versions.

This workspace's crate split follows [ADR 0002](../../../docs/adr/0002-split-crate-mike.md).

Commit `Cargo.lock` for binary projects (reproducible builds).

See `references/architecture-examples.md` -- "Workspace Layout" for the directory structure.

## DRY Principles

### Rule of Three

Duplicate first, abstract second. Write concrete code until you see the same pattern three times, then extract. Premature abstraction in Rust is costly because generic code produces worse compiler error messages and adds cognitive overhead.

### Tools for reuse (decision table)

| Tool           | Use When                                          |
| -------------- | ------------------------------------------------- |
| Generics       | Function operates identically on multiple types   |
| Traits         | Shared behavior across types at module boundaries |
| `macro_rules!` | Repetitive patterns, DSLs, test generation        |
| Derive macros  | Trait implementation from struct/enum definitions |

### When DRY hurts

- **Over-generic functions** -- 4+ trait bounds signals you should use concrete types instead
- **Trait for one implementation** -- wait for the second consumer before extracting a trait
- **Macro soup** -- if a macro is harder to understand than the duplicated code, keep the duplication
- **Type-level gymnastics** -- complex associated types for "flexibility" that nobody exercises

Derive macros (`#[derive(Debug, Clone, Serialize)]`) are the community's preferred boilerplate reduction: declarative, readable, zero runtime cost.

## Clippy and Linting

Lint policy is `.cargo/config.toml` (rustflags) plus `clippy.toml` thresholds; `scripts/lint-rust` grades the structural limits in AGENTS.md.

**Never use `#[allow(...)]` to suppress lints.** Fix the underlying code instead. `#[allow(dead_code)]` means the code should not exist. `#[allow(clippy::expect_used)]` means you need to use `?` with proper error propagation. If a lint fires, the lint is right.

## Documentation Practices

This repository has no comments in Rust, doc comments included (`.claude/rules/rust-database-reliability.md`). Names, small functions and tests carry the meaning; `docs/` carries the user-facing account.

## Dependency Management

### Before adding a dependency

Ask: can you write this in under 50 lines of code? If yes, consider inlining.
### Version strategy

- Semver ranges for library crates
- `[workspace.dependencies]` for centralized version management across workspace members

## Configuration and Profiles

Use the `clap` derive pattern: CLI args, environment variables, and defaults in a single struct. Validate all configuration at startup -- fail fast with clear error messages rather than discovering bad config at runtime.

Secrets (API keys, tokens) come from environment variables only. Never accept secrets as CLI flags (visible in `ps` output).

### Cargo release profile

Profiles live in the root `Cargo.toml`: `dist` for releases (thin LTO), `infra` for our own deploys (no LTO, 64 codegen units), `debugging` for full DWARF. Change them there, not per crate.

See `references/architecture-examples.md` -- "Clap Derive Configuration" for an example.

## Observability

Use the `tracing` crate (the Rust ecosystem standard). The `#[instrument]` attribute creates a span for each function call. Use `skip` for large or non-Display arguments, and `fields` for structured context.

**Always use structured fields, never string interpolation.** Structured fields enable filtering and aggregation in log analysis tools. The message string should be a constant label describing the event; the variable data goes in fields.

### Log level guidelines

- `error!` -- operation failed, needs human attention
- `warn!` -- degraded but functioning (e.g., retry succeeded)
- `info!` -- normal operations worth recording (server started, request handled)
- `debug!` -- detailed operational info (cache hit/miss, parsed values)
- `trace!` -- very verbose, development only (individual SSE events, raw bytes)

### OpenTelemetry bridge

`tracing-opentelemetry` bridges tracing spans to OTel exporters. Span naming convention: `module.operation` (e.g., `proxy.forward_request`, `store.prune_expired`). Use `skip_all` in `#[instrument]` then explicitly list only the fields worth recording.

See `references/architecture-examples.md` -- "Tracing Instrumentation" and "Structured Logging" for right/wrong examples.

## Anti-Patterns

**God structs** -- a single struct holding all application state with dozens of fields. Split into focused types: `ProxyState`, `StoreState`, each with a clear responsibility.

**Business logic in main.rs** -- makes code untestable from integration tests. Keep main.rs as a thin wiring shell.

**`pub` on everything** -- creates accidental public API surface that constrains future refactoring. Widen visibility deliberately.

**Unbounded collections** -- a `Vec` or `HashMap` that grows without limit will eventually exhaust memory. Always set capacity bounds or implement pruning for long-lived collections.

**Blocking in async** -- calling synchronous I/O or CPU-heavy work inside an async function blocks the executor. Use `tokio::spawn_blocking` for CPU work or `tokio::fs` for file I/O.
