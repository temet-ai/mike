---
name: rust-code-review
description: "Guides Rust code review with a structured checklist and common feedback patterns. Use when reviewing Rust pull requests, checking code quality, evaluating API design, or looking for safety and performance issues in Rust code. Covers ownership review, error handling review, concurrency review, unsafe audit, red flags."
---

# Rust Code Review

## Table of Contents

- [Overview](#overview)
- [Scope of a Review](#scope-of-a-review)
- [Review Checklist](#review-checklist)
- [Common PR Feedback Patterns](#common-pr-feedback-patterns)
- [Red Flags](#red-flags)
- [Review Depth by Change Size](#review-depth-by-change-size)
- [Anti-Patterns in Review](#anti-patterns-in-review)

## Overview

Provides a structured approach to reviewing Rust code across seven dimensions that matter most for correctness, safety, and maintainability. Apply this checklist to pull requests, code audits, and quality evaluations of any Rust codebase.

## Scope of a Review

Judge the diff against its ask: the issue, or the findings being fixed.

- **First round:** the change and the code it touches. Small cosmetic or quality-of-life fixes inside that code, that fit it, may be raised here, once.
- **Later rounds:** only whether each earlier point is fixed and what the fix commits broke. Raise nothing new unless those commits brought it in.
- **Outside this change:** anything larger, or outside the code the change touches, that the change does not make worse, is not a point. List it under `Outside this change` after the verdict; it does not block, and the author files an issue for it.

## Review Checklist

### Ownership and Borrowing

- Is `Clone` justified, or can the code borrow instead? Every `.clone()` should have a reason beyond "it compiled."
- Are function parameters borrowing where ownership is not needed? Prefer `&str` over `String`, `&[T]` over `Vec<T>` for read-only access.
- Look for `Rc<RefCell<T>>` or `Arc<Mutex<T>>` used as a first resort rather than restructuring ownership.

### Error Handling

- Does the code use specific error types (`thiserror` enums for libraries, `anyhow` with `.context()` for binaries)?
- Are all `?` operators accompanied by meaningful context, not just bare propagation?
- Confirm zero `unwrap()` or `expect()` in non-test code. If present, demand justification or replacement with `?`.

### Type Design

- Can illegal states be constructed? If two bools gate behavior, an enum with named variants is clearer and prevents impossible combinations.
- Are newtypes used where primitive types carry domain meaning (e.g., `UserId(u64)` instead of raw `u64`)?
- Check that struct fields enforce invariants at construction time, not at use sites scattered through the codebase.

### API Surface

- Is visibility minimal? Start at `pub(super)`; widen only when needed. Anything `pub` is a commitment to external callers.
- Do method receivers match intent? `&self` for reads, `&mut self` for mutation, `self` for consuming operations.
- Are naming conventions consistent with the Rust API Guidelines? Methods that return `bool` start with `is_` or `has_`. Conversions follow `as_`/`to_`/`into_` conventions.

### Concurrency

- No lock guards held across `.await` boundaries. This causes deadlocks in async code.
- Every `tokio::spawn` must have its `JoinHandle` stored or managed via `JoinSet`. Detached tasks are silent failure sources.

### Performance

- Prefer iterators over manual index loops. Iterator chains communicate intent and enable compiler optimizations.
- No unnecessary allocations in hot paths. Watch for `format!()` where a `&str` would suffice, or `to_string()` called repeatedly on static data.
- For bodies larger than 1MB, use `spawn_blocking` for JSON parsing rather than blocking the async runtime.

### Safety

- This repository has no Rust comments: the reason an `unsafe` block's invariants hold goes in the commit message.
- `unsafe` scope should be minimal -- only the operation that requires it, not the surrounding logic. If a safe alternative exists, use it.

## Common PR Feedback Patterns

These are shorthand comments experienced Rust reviewers leave. Understanding what they signal helps you respond or use them yourself.

| Feedback                                    | What It Signals                                                              |
| ------------------------------------------- | ---------------------------------------------------------------------------- |
| "Can this take `&str` instead of `String`?" | The function does not need ownership; reduce caller burden                   |
| "Why is this `Clone`?"                      | Justify the derive or switch to borrow-based design                          |
| "This should be an enum, not a bool flag"   | Two bools create 4 states; if only 2-3 are valid, model them explicitly      |
| "Hold the lock for less time"               | Compute outside the lock scope, only write inside it                         |
| "Explain the safety invariant"              | `unsafe` with no invariant stated in the commit is unacceptable                   |
| "Do you need this generic?"                 | If there is only one concrete user, the generic adds complexity for no value |
| "This allocates in a loop"                  | Move allocation outside the loop, or use an iterator chain                   |

## Red Flags

These warrant immediate pushback or rejection. They indicate either missing safety practices or design problems that will compound.

- **`unsafe` with no stated invariant** -- The author has not reasoned about invariants. Reject until the commit message states them convincingly.
- **`#[allow(clippy::*)]`** -- The lint is almost always right. Suppressing it hides real issues. Demand the underlying code be fixed instead.
- **`unwrap()` in non-test code** -- A potential production panic. Replace with `?` and proper error context, or explain why the value is guaranteed to be present.
- **`Arc<Mutex<T>>` as the first solution** -- Usually indicates the author has not considered channels, ownership transfer, or restructured data flow. Ask what alternatives were evaluated.
- **Generic parameters with no second user** -- Premature abstraction. Concrete types first; generify when a second concrete user appears.
- **`pub` on everything** -- Leaking implementation details into the public API. Every `pub` item is a maintenance commitment.
- **`#[allow(dead_code)]`** -- If the code is not used, it should not exist. Delete it or explain the planned use.

## Review Depth by Change Size

Not every PR needs the same level of scrutiny. Match depth to risk.

**Small PRs (under 100 lines changed):**

- Line-level review. Read every line of the diff.
- Focus on correctness of the specific change: error handling, ownership, naming.
- Verify the change does not widen API surface unintentionally.

**Medium PRs (100-500 lines):**

- Read the full diff but prioritize public API changes and unsafe code.
- Check that new types follow the project's existing patterns.
- Verify test coverage for new code paths and error conditions.

**Large PRs (over 500 lines):**

- Architectural review first. Understand the module structure and data flow before reading individual lines.
- Focus on public interfaces, error boundaries, and concurrency patterns. Trust formatting and naming to linting.

## Anti-Patterns in Review

Behaviors that make reviews less effective, whether you are the reviewer or the author.

**Nitpicking style over substance:** Commenting on brace placement or import ordering when clippy and rustfmt handle those. Save review bandwidth for ownership design, error handling, and correctness.

**Rubber-stamping:** Approving without reading the diff, especially for code that touches `unsafe`, concurrency, or public API. A quick approval on risky code creates a false sense of safety.

**Ignoring unsafe blocks:** Treating `unsafe` as "the author probably knows what they are doing." Every `unsafe` block is a contract -- review its stated invariant as carefully as you would review a proof.

**Reviewing only the happy path:** Checking that the code works when inputs are valid, but not examining error paths, edge cases, or what happens when upstream services fail.

**Demanding unnecessary generics:** Pushing for trait bounds and generic parameters when there is a single concrete type in use. This adds complexity without value and violates the "concrete first" principle.
