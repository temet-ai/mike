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
- mike runs PostgreSQL 19. New SQL may use `ON CONFLICT DO SELECT` and `RETURNING old/new`; when
  one replaces `DO NOTHING`, the caller must still be able to tell an insert from a duplicate.
- Spell out `STORED` on a generated column that will be indexed: an unspecified one is virtual
  and cannot be. Default a new database-owned UUID to `uuidv7()`, and prefer a bigint identity key
  where nothing outside the database needs the id.

## Tests

- Keep cumulative testcase time within 15 seconds per crate across all tiers. For a crate
  already over budget, reduce the affected cost and report the remaining excess; do not add
  more runtime debt. Measure changed crates before and after using JUnit, separately from
  compilation and elapsed parallel execution; see `docs/DEVELOPMENT.md#test-runtime`.
- Keep decision and transformation tests independent of databases, HTTP and processes.
  Integration tests prove the boundary behavior; avoid repeating a pure case matrix through
  an expensive fixture when that same matrix can exercise the underlying decision directly.
- Test deadlines and backoff with a controlled clock. Keep production durations unchanged;
  cover the boundary and recovery with virtual time, and retain real I/O assertions in the
  integration test. Tokio's clock does not advance PostgreSQL or `std::time::Instant`.
  Resume it before unrelated real I/O; do not let automatic time advancement trigger socket
  or database timeouts during setup.
- Synchronize on the full observable result using a notification, task completion, or a
  bounded state check. A committed row can precede in-memory cleanup. Do not use a fixed
  sleep to guess that background work finished, or add retries to conceal a race.
- Reuse `TestDb`'s migrated template. Do not rerun migrations or create an isolated
  database for every ordinary assertion. Nextest starts a process per test, so a process-local `OnceCell` does not amortize setup across the suite.
- Keep coverage and test-tier membership when optimizing. Do not raise a budget, omit
  assertions, ignore tests, or increase concurrency to make an over-budget crate look fast.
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
