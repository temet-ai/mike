---
title: A part declares everything it needs in one file
status: active
created: 2026-12-22
updated: 2026-12-22
summary: Adding a setting, toggle, job or route meant editing central lists in two or three crates. A part now declares all four in one part.rs in its own crate, and crates/mike/src/parts.rs lists the parts. The central registries read that list beside their own entries. New features start as a part; old code becomes one only when it is rewritten for another reason. Tables stay where ADR 0003 puts them.
---

# ADR 0005 — A part declares everything it needs in one file

Builds on [ADR 0002](0002-split-crate-mike.md) (which crate owns what) and
[ADR 0003](0003-schema-per-crate.md) (tables).

## Decision

A **part** is one feature of mike: its code in one module of the crate that owns it, and a `part.rs`
there whose `part()` returns a `Part`, a plain struct with a name and four lists: settings, toggles,
jobs and routes. The type is in `crates/mike-base/src/parts/`. The one list of parts is `all()` in
`crates/mike/src/parts.rs`. `feature_settings::install()` registers it before mike reads any setting,
and the settings list, the toggle list, the worker roles, the expected workers, the route manifest and
the router then read the parts beside their own entries.

**What a part owns.** Its settings with their defaults, ranges and page text; its toggles; the lease
roles, records and start of its jobs; its routes with their handlers and coverage reasons; the tables
ADR 0003 gives its crate. A setting is declared by the call that reads it (`from.int("key", 14, 1..=90,
"Label", "Description")`), so no key is written twice.

**What a part may not reach into.** Another part's settings and toggles, and the tables it writes: call
that part's Rust API. The central lists: a part adds nothing to `BASE_TOGGLES`, `KNOWN_ROLES`,
`WORKERS`, a `meta_*.rs` or a manifest group. A state above its crate: its jobs and handlers take the
state of its own layer, such as `KnowledgeState`, and `part()` stays generic over the program's state.

**How a part is added.**

1. Write the feature in one module of its crate, with a `part.rs`; its handlers go in that crate's
   `api/`, the only place `scripts/lint-rust-architecture` allows axum.
   `crates/mike-knowledge/src/rerank_nightly/part.rs` is the example.
2. Add its `part()` to `all()` in `crates/mike/src/parts.rs`.
3. Run `scripts/cx nextest run -p mike parts::`. It names the part and the fix for a `part.rs` that is
   not in `all()`, a key declared twice, a setting or toggle without a description, a job without a role
   and a route without a reason.

A feature that has not moved gets a `part.rs` with only what is new.

**When old code moves.** Parts do not make old merges smaller: the last 82 merges that changed Rust
touched a median of 21.5 files, and still would have had the judges and the lessons been parts. So
nothing is moved for its own sake, and those two do not follow as jobs of their own. New features start
as a part. Old code becomes one when it is rewritten for another reason, and that change deletes its old
wiring.

## What stays central on purpose

| What | Why |
|---|---|
| Tables: migration, `.sqlx`, `docs/SCHEMA.md` | One ledger applies migrations in order (ADR 0003) |
| Toggles and settings fixed for a session's life | Their values are frozen and stored together per session |
| Settings that `mike-base` reads itself | A low crate cannot read a part above it |
| `docs/user-guide/settings.md` | The guide says in its own words what each toggle does; a test finds a missing one |
| The order of start-up | `serve/` decides it; a part says only how its jobs start |

Central until a part needs it: setting kinds other than on/off, whole number, number, line and text (one
reader each in `parts/settings.rs`), settings per machine, scheduled scripts, MCP tools, and a role of
its own for a job's model calls (`LlmRole`, which a database check also lists).

## Alternatives

Two were tried in code with handlers over one state, over two states and over the whole `AppState`.

- **An object-safe trait with default methods.** It needs the same type bounds, and adds a type and a
  method signature per kind. mike's parts keep no state of their own, so `dyn` gave nothing back.
- **A struct over the part's own state, adapted by the list.** It frees the author of the generic, but
  fixes the state when the router is built: a hook installed later was missed, and a handler over two
  states failed to compile with an error that did not say why.
- **Macros or link-time collection** (`inventory`). Not tried: they hide where an entry comes from.

## Consequences

- A setting, toggle, job or route of a part changes files in one crate, so only that crate and those above
  it are rebuilt. A line in `mike-base` rebuilds them all ([ADR 0004](0004-mike-base-is-not-split.md)).
- Parts and central entries stay side by side. The check refuses a key that both declare.
- `FeatureSettings` (ADR 0002, S7) stays for the settings already moved with it and for those of a
  session. A new feature uses a part.
- The interface is in `mike-base`, below every crate that can hold a part.
