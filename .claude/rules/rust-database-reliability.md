---
paths:
  - "**/*.rs"
  - "**/*.sql"
  - "**/tests/**"
  - "**/Cargo.toml"
title: Rust, database and reliability
status: active
summary: Rust conventions, set-based SQL, test isolation and outbound-call resilience.
---

# Rust, database and reliability

## Rust

- Write no Rust comments, including doc comments, disabled code and TODOs. Use names,
  types, small functions and tests; put rationale in commit messages or design records.
  Delete comments you touch instead of editing them.
- Existing `grader-allow:` markers are exempt from this rule; add no new ones. This
  convention applies to `.rs` files, not docs, scripts or frontend code.

## SQL

- Use set operations, not per-row inserts or correlated scalar subqueries. For one row per
  group use `DISTINCT ON` or a window function. `EXISTS`, `IN`, uncorrelated subqueries,
  derived tables and `LATERAL` are allowed.
- Carry surrogate IDs through `RETURNING id`; do not recover them by querying a content hash.
  Do not index or add `UNIQUE` to a SHA column. An `INCLUDE` payload is allowed.

## Tests

- Keep one test file per concern and name tests `{what}_{condition}_{expected}`. Cover
  error paths of `Result`-returning functions; do not use `unwrap()` in setup and give ignored
  tests a reason. Do not add wall-clock read-timeout tests for the config-enforced invariant.
- Use `TestDb` from `crates/mike-base/src/store/persistence/test_support/`; never the capture DB
  or its hosting instance. `TestDb::acquire` is shared: own rows with unique IDs, do not
  assert global counts or emptiness, truncate tables or issue unscoped deletes.
- Use `TestDb::acquire_isolated` when an empty/private DB is required, not a shared-DB mutex.
  Call `handle.cleanup().await`; `Drop` is a fallback.

## Repeating outbound calls

- Back off exponentially on failure and reset on success. Use a circuit breaker across
  consecutive failures, pause calls during cooldown and probe before resuming.
  `crates/mike/src/db_listener/mod.rs` is the reference.
- Respect transient/permanent classification. Permanent failures become inspectable
  terminal states or dead letters; claims exclude exhausted or recently failed work.
- Derive health from real call outcomes, not configured keys or URLs. Report degraded/inert
  states and a remedy through `/api/capabilities` and `/api/health`; reuse
  `frontend/src/lib/components/home/CapabilityBanner.svelte` for the alert.
