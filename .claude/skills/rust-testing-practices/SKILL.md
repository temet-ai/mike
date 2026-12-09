---
name: rust-testing-practices
description: "Guides Rust testing strategy and test architecture. Use when writing unit tests, integration tests, property-based tests, or snapshot tests in Rust, when setting up wiremock or async test infrastructure, or when designing testable code with dependency injection. Covers proptest, insta, wiremock, tokio::test, test organization, mocking hierarchy."
---

# Rust Testing Practices

## Table of Contents

- [Overview](#overview)
- [Test Strategy](#test-strategy)
- [Writing Testable Code](#writing-testable-code)
- [Unit Tests](#unit-tests)
- [Integration Tests](#integration-tests)
- [Property-Based Testing](#property-based-testing)
- [Snapshot Testing](#snapshot-testing)
- [Async Testing](#async-testing)
- [Mocking Hierarchy](#mocking-hierarchy)
- [Anti-Patterns](#anti-patterns)

## Overview

Provides guidance on Rust test strategy, test architecture, and the ecosystem of testing tools (proptest, insta, wiremock, tokio::test). Focuses on writing testable code through ownership patterns and dependency injection, choosing the right test type for each situation, and avoiding common pitfalls that lead to brittle or slow test suites.

## Test Strategy

Choose the test type based on what you are verifying:

| Test Type   | Verifies                             | Speed  | When to Use                                                    |
| ----------- | ------------------------------------ | ------ | -------------------------------------------------------------- |
| Unit        | Logic correctness                    | Fast   | Pure functions, parsers, state machines, transformations       |
| Integration | Composition correctness              | Medium | HTTP roundtrips, database queries, multi-component flows       |
| Property    | Invariant holds across random inputs | Medium | Serialization roundtrips, idempotency, header passthrough      |
| Snapshot    | Output stability                     | Fast   | Error messages, CLI output, API response shapes, serialization |

Start with unit tests for any new function. Add integration tests when components interact across boundaries. Use property tests when "for all valid inputs, X holds" is the natural specification. Use snapshot tests when the exact output matters but is tedious to assert field-by-field.

## Writing Testable Code

Rust's ownership model gives you testability for free when you lean into it.

**Constructor injection through struct fields.** Pass dependencies as arguments to `new()`. No DI framework needed -- Rust's type system handles it. Start with concrete types; introduce a trait only when you have 2+ implementations (the "two-impl rule").

**Traits at boundaries, not everywhere.** Define traits at the seam between your code and external systems (HTTP clients, databases, filesystems, clocks). Internal logic with one implementation does not need a trait -- it adds boilerplate without benefit.

**Ownership as test isolation.** Pure functions (`fn foo(input: &str) -> Output`) need no mocking. `&self` methods have no hidden mutation. Move semantics force fresh values per test, preventing coupling between test cases.

See `references/test-code-examples.md` for a DI constructor injection example.

## Unit Tests

Tests for `foo.rs` go in a sibling `foo_tests.rs`, declared with `#[cfg(test)]` (see rust-developer). A child module still sees the parent's private items.

**Naming convention:** `{what}_{condition}_{expected}` -- for example `parse_event_valid_message_start` or `extract_model_missing_field_returns_none`.

**Return `anyhow::Result`** from test functions instead of using `unwrap()`. This produces better error messages on failure and matches the project's error handling style.

**Testing private functions** is fine when they contain complex logic worth verifying in isolation. Rust's module system makes this natural -- the `tests` submodule has access to everything in its parent.

See `references/test-code-examples.md` for a unit test example with `anyhow::Result`.

## Integration Tests

Integration tests live in `tests/` at the crate root. Each file compiles as a separate crate with access only to `pub` items. This enforces that your public API is sufficient.

**Shared helpers** go in `tests/common/mod.rs` (or `tests/common/` as a module directory). Typical helpers: proxy startup, `wait_for_ready()`, wiremock configuration, custom assertion functions.

**Organize by concern**, one file per concern: `roundtrip.rs`, `streaming.rs`, `headers.rs`, `concurrency.rs`. Avoid a single `tests/integration.rs` that grows without bound.

**wiremock for HTTP tests.** Start a `MockServer`, mount response templates, point your client at `mock_server.uri()`. This tests real HTTP behavior without hitting external services. For SSE streaming, build response bodies as formatted event strings with `content-type: text/event-stream`.

For scenarios wiremock cannot handle (mid-stream drops, partial writes), use a raw `TcpListener` that writes HTTP responses byte-by-byte with controlled timing. See `references/test-code-examples.md` for both approaches.

## Property-Based Testing

Use proptest to generate random inputs and verify that properties hold. Proptest automatically shrinks failing cases to minimal reproductions.

**Properties worth testing:**

- **Roundtrip:** encode then decode produces the original value (serialization, header conversion)
- **Idempotency:** applying an operation twice equals applying it once (normalization, formatting)
- **Invariant preservation:** output always satisfies a constraint (length bounds, valid UTF-8, sorted order)
- **No panics:** function handles arbitrary input without crashing

See `references/test-code-examples.md` for a body roundtrip example.

## Snapshot Testing

Use insta for snapshot tests. Call `assert_yaml_snapshot!()` or `assert_json_snapshot!()` and insta stores the expected output in a snapshot file.
**Ideal for:**

- Serialization output (JSON/YAML representations of structs)
- Error messages (exact wording matters for user experience)
- CLI output (formatted tables, help text)
- API response shapes (catching unintended schema changes)

Snapshot tests complement property tests -- properties verify invariants across random inputs, snapshots pin specific outputs for stability.

## Async Testing

Use `#[tokio::test]` for async test functions. The default single-threaded runtime (`current_thread`) is sufficient for most tests and avoids flakiness from true concurrency.

**Time manipulation with `start_paused`.** Use `#[tokio::test(start_paused = true)]` to test time-dependent logic without real delays. `tokio::time::advance()` resolves instantly, making tests for timeouts, intervals, and pruning schedules run in milliseconds instead of minutes.

All async tests should return `anyhow::Result<()>` and use `?` instead of `unwrap()`.

## Mocking Hierarchy

The Rust community has a clear preference ordering:

1. **Real implementations** -- use the actual component when feasible (in-memory stores, real parsers)
2. **Fakes** -- wiremock for HTTP; for the database, `TestDb` (`crates/mike-base/src/store/persistence/test_support/`) on the `mike-test-pg` Postgres, never SQLite or the capture DB
3. **Mocks** -- last resort when real or fake is impractical (mockall for complex trait boundaries)

**wiremock over mocking reqwest.** Test at the HTTP boundary, not the implementation. A wiremock-based test catches real HTTP issues (headers, status codes, content types) that a mocked client would miss.

**When mocking is justified:** External services with no local equivalent, or when you need to verify specific interaction patterns (call count, argument matching).

## Anti-Patterns

**God structs with 10+ dependencies.** A struct that requires ten things to construct is untestable in practice. Split into focused types that each take 2-3 dependencies.

**`Arc<Mutex<T>>` everywhere.** Shared mutable state is hard to test because tests cannot run in isolation. Prefer channel-based designs where components communicate through messages.

**20-method traits.** A trait with many methods is painful to mock and violates interface segregation. Split into focused traits at natural boundaries.

**Happy-path-only testing.** Every `Result`-returning function needs at least one `Err` path test. The error paths are where bugs hide -- test them explicitly.

**Test coupling through shared mutable state.** Each test should set up its own state. Never rely on test execution order or shared global state.

**Ignoring tests without explanation.** Give every ignored test its reason in the attribute: `#[ignore = "needs a database"]`. Ignored tests rot quickly and silently.
