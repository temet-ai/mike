---
name: inspect-route
description: Add a route to mike's inspect API in its feature's part.rs, and, when a client such as tether takes over what a proxy pipeline stage adds, make that stage stand aside for the session with a `*_served_by_client` outcome. Use whenever you add or move an /api/* handler, a Coverage::Exempt entry, a "served by client" mark, or a test that a stage declines for one session and still runs for another.
---

# Inspect route, and a stage that stands aside

The worked example is `POST /api/sessions/{id}/context`: read
`api/session_context.rs`, `api/session_context/tests.rs` and
`reminders/client_context_tests.rs` before writing your own.

## 1. The handler

- The handler lives in the `api/` of the crate that holds the feature, with its tests in a sibling file;
  `scripts/lint-rust-architecture` refuses axum elsewhere.
- Take `State(state)` of the feature's own layer (`KnowledgeState`, `LaunchState`, `BaseState`;
  `AppState` only from `mike-features` up), `Path(id): Path<String>`, then `Json(body)` or
  `Query(q)`; return `Result<Json<Answer>, StatusCode>`.
- First line: `let Ok(session) = Uuid::parse_str(&id) else { return Err(StatusCode::BAD_REQUEST); };`.
  An unknown named thing (tool, agent) is `StatusCode::NOT_FOUND`; an unknown project is a
  normal answer with empty or null fields.
- Render text with the stage's own builder function, never a copy of its format string, so
  the route and the stage cannot drift. If the builder is private, widen it to `pub(crate)`.

## 2. The declaration

The route is one entry in `routes` of the feature's `part.rs`
([ADR 0005](../../../docs/adr/0005-parts.md); `crates/mike-knowledge/src/rerank_nightly/part.rs` is
the example):

```rust
Route::new(route("POST", "/api/...", Coverage::Exempt { reason: "..." }), handler)
```

- A feature without a `part.rs` gets one, and one line in `crates/mike/src/parts.rs`. Add nothing to
  `api/manifest/`.
- `.waited()` is for an answer that may take longer than the request time limit.
- The reason names who calls the route and why an investigating session has no use for it.
  `scripts/cx nextest run -p mike parts::` names a route with an empty one.

## 3. The stand-aside mark

- Keep the mark in the stage's own module as a process-wide set, as
  `reminders/client_context.rs` keeps `REMINDERS_SERVED`:
  `static REMINDERS_SERVED: LazyLock<DashSet<String>> = LazyLock::new(DashSet::new);` with
  `pub(crate) fn mark(session_id: &str)` and `pub(crate) fn is_served(session_id: &str) -> bool`.
  This needs no `AppState` field (an `AppState` field also means editing
  `crates/mike-features/src/state/construction.rs`). The `self_identity_served` and
  `change_record_tail_served` fields are the older form; leave them.
- The route marks the session only when it actually answered the stage's content (toggle on,
  not a template seat), so a session that was refused still gets the proxy's injection.
- The mark is memory only: after a restart the stage may inject once more until the client
  calls again. Say so in the doc you touch.

## 4. The stage declines

At the top of the stage's `apply`, before any other work:

```rust
if client::is_served(ctx.session_id) {
    body.record_unchanged("<stage>", "<stage>", "<stage>_served_by_client");
    return;
}
```

Use the stage name string its other `record_unchanged` calls already use. Change nothing
else in the stage, so a session that never called the route behaves exactly as before.
