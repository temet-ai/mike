---
name: rust-async-patterns
description: "Guides async Rust development with tokio patterns and safety rules. Use when writing async functions, using tokio::spawn or select!, implementing SSE streaming, designing graceful shutdown, or debugging Send/Sync errors. Covers cancellation safety, lock discipline, structured concurrency, channels, CancellationToken."
---

# Rust Async Patterns

## Overview

Provides decision rules and safety patterns for writing async Rust with tokio. This skill prevents the most common async bugs -- held locks, orphaned tasks, cancel-unsafe select branches, and unbounded channels -- by encoding the rules that are easy to forget under deadline pressure.

## Table of Contents

- [Tokio Primitives](#tokio-primitives)
- [Cancellation Safety](#cancellation-safety)
- [Lock Discipline](#lock-discipline)
- [Structured Concurrency](#structured-concurrency)
- [Stream and Channel Patterns](#stream-and-channel-patterns)
- [Graceful Shutdown](#graceful-shutdown)
- [Anti-Patterns](#anti-patterns)

## Tokio Primitives

Choose the right spawn mechanism based on the task's lifecycle and relationship to its caller.

| Mechanism         | Use when                              | Lifecycle                                  |
| ----------------- | ------------------------------------- | ------------------------------------------ |
| `tokio::spawn`    | Independent background work           | Lives until completion or runtime shutdown |
| `JoinSet`         | Collection of similar tasks (fan-out) | All cancelled when the `JoinSet` drops     |
| `select!`         | Racing two or more futures            | Losing branch's future is **dropped**      |
| `.await` (inline) | Sequential dependency                 | Tied to caller's lifetime                  |
| `spawn_blocking`  | CPU-bound or blocking I/O (>1ms)      | Runs on blocking thread pool               |

**Decision guide:**

- If you need the result before continuing, just `.await` it inline -- do not spawn.
- If you have N independent items of the same shape, use `JoinSet`. It gives you automatic cancellation on drop and collects results as they finish.
- If you need "first one wins" semantics (e.g., data OR timeout OR shutdown signal), use `select!` -- but check every branch for cancellation safety first.
- If you must call synchronous code (JSON parsing of large bodies, file I/O via `std::fs`), use `spawn_blocking` to avoid starving the async runtime.

## Cancellation Safety

Every `.await` point is a potential cancellation point. When `select!` resolves one branch, it drops the futures in all other branches. If a dropped future had done partial work, that work is lost silently.

**Cancel-safe operations** (safe inside `select!`):

- `mpsc::Receiver::recv()` -- no partial state
- `oneshot::Receiver` -- atomic resolve-or-not
- `CancellationToken::cancelled()` -- pure signal
- `tokio::time::sleep()` -- no side effects

**Not cancel-safe** (partial work lost on drop):

- `mpsc::Sender::send()` -- message may be consumed from caller but not delivered
- `AsyncReadExt::read_exact()` -- partial bytes read, then lost
- Any multi-await sequence with side effects between awaits

**Rule:** If the operation has observable side effects (network send, state mutation, partial read), do not put it directly in a `select!` branch. Either use the synchronous variant (`try_send`) or restructure so the side-effecting work happens after the select resolves.

See `references/async-code-examples.md` for concrete right/wrong examples.

## Lock Discipline

Two rules:

**Rule 1: Never hold a lock guard across an `.await` point.** The lock stays held for the entire duration of the awaited I/O, starving every other task that needs that lock. Acquire late, release early.

**Rule 2: Use `tokio::sync::Mutex` or `RwLock` when the guard can meet an `.await`.** A `std::sync::Mutex` blocks the OS thread, and with it the tokio worker; it is acceptable only for a critical section with no `.await` that finishes in microseconds.

The general pattern: do all I/O first, then acquire the lock, mutate, and let the guard drop immediately. When you need read-then-write, clone the data out under a read guard, drop it, do your transformation (which may involve `.await`), then acquire a write guard to store the result.

See `references/async-code-examples.md` for the lock discipline examples.

## Structured Concurrency

Every spawned task needs three things:

- **A clear owner** -- something holds the `JoinHandle` or the `JoinSet`
- **A cancellation path** -- a `CancellationToken` or the owner dropping the handle
- **Its result awaited** -- either directly or via `JoinSet::join_next()`

If any of these is missing, you have an orphaned task. Orphaned tasks leak resources, make shutdown unreliable, and silently swallow panics.

**Practical rules:**

- Prefer `JoinSet` over bare `tokio::spawn` when managing multiple tasks. The set cancels all tasks on drop.
- Pass a `CancellationToken::child_token()` to each spawned task so that cancelling the parent cascades.
- In graceful shutdown, `await` all handles before exiting. Do not rely on runtime drop to clean up.
- If a task panics, `JoinHandle::await` returns `Err(JoinError)`. Handle it -- do not silently drop the handle.

## Stream and Channel Patterns

### mpsc (multi-producer, single-consumer)

Use bounded `mpsc::channel(capacity)` for pipeline stages. The bounded capacity provides backpressure -- senders block when the buffer is full, which prevents unbounded memory growth.

Choose capacity based on the use case: small (8-32) for request pipelines where backpressure is wanted quickly, larger (256-1024) for high-throughput event buses where bursts are expected.

### broadcast (multi-consumer fan-out)

Use `broadcast::channel` when multiple consumers need the same data (e.g., SSE tee pattern -- one upstream stream fanned out to multiple HTTP clients). Each subscriber gets an independent receiver with its own read position.

Slow consumers that fall behind receive a `Lagged(n)` error, telling them how many messages they missed. Handle this explicitly -- it is not a fatal error, just a signal to catch up or reconnect.

### watch (single-value broadcast)

Use `watch::channel` for configuration or state that consumers only need the latest value of (e.g., current config, health status). Receivers see only the most recent value, not a queue.

## Graceful Shutdown

Use `CancellationToken` from `tokio_util` as the single shutdown coordination mechanism:

- Create a root token at startup.
- Wire `tokio::signal::ctrl_c()` (or your signal handler) to call `token.cancel()`.
- Pass `child_token()` to each subsystem. Cancelling the root cascades to all children.
- Each long-running loop uses `select!` with `token.cancelled()` as one branch.
- After cancellation, await all `JoinHandle`s / `JoinSet`s with a timeout. If tasks do not finish within the grace period, drop them (which triggers cancellation) and exit.

This replaces ad-hoc approaches like shared `AtomicBool` flags or `oneshot` channels for shutdown signaling. `CancellationToken` is cancel-safe, cloneable, and hierarchical.

See `references/async-code-examples.md` for a complete shutdown example.

## Anti-Patterns

### Orphaned tasks

`tokio::spawn(async { ... });` with the `JoinHandle` discarded. The task runs detached -- you cannot cancel it, cannot observe its panics, and it blocks graceful shutdown. Store every handle in a `JoinSet` or a struct field.

### Lock held across await

Covered in [Lock Discipline](#lock-discipline). This is the single most common async bug in Rust codebases. Clippy does not catch all cases -- be vigilant in review.

### Unbounded channels

`mpsc::unbounded_channel()` provides no backpressure. A fast producer and slow consumer will grow memory without limit. Use bounded channels and handle the `Full` case.

### send() inside select!

`mpsc::Sender::send()` is not cancel-safe. If the other `select!` branch wins, the partially-completed send is dropped and the message is lost. Use `try_send()` instead, which completes synchronously.

### Blocking the runtime

Calling `std::fs::read()`, `std::thread::sleep()`, or CPU-heavy computation (>1ms) on a tokio worker starves other tasks on that thread. Use `spawn_blocking` or `tokio::fs` for file I/O.

### std::sync::Mutex in async

See Lock Discipline, Rule 2.

## References

- `references/async-code-examples.md` -- concrete code patterns for all topics above
