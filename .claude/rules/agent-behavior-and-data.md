---
paths:
  - "**/*.rs"
  - "**/*.sql"
  - "**/*.toml"
  - "**/*.svelte"
  - "**/*.ts"
  - "crates/mike/src/**"
  - "crates/mike-mcp/**"
title: Agent behavior and data handling
status: active
summary: Opt-in mutation and egress, complete capture and inspection, stable prompt caching and shared steering policy.
---

# Agent behavior and data handling

## Feature defaults

- A fresh install forwards client bytes and upstream responses unchanged and sends no
  captured content off-machine. Traffic mutation and content egress default off, including
  injection, compression, interception, proxy tools, LLM analysis, remote embeddings and
  exports containing captured text.
- Other toggles use justified defaults. Every toggle has a config-write API and `/settings`
  control, with live-versus-restart behavior stated. A new default never overwrites an
  operator's stored choice.

## Capture and inspection

- Codex proxy capture retains complete received request and response content. Metadata
  observation is a separate projection and cannot discard captured bytes. Provider parsing,
  byte segmentation and request splicing belong in `mike-codex`; the host owns generic
  persistence and shared injection policy. Capture, identity and mail do not use hooks.
- Original and modified requests have distinct documents with unchanged chunks referenced
  by returned surrogate IDs. Do not introduce Codex capture quotas, body limits or expiry
  policies without an explicit operator decision. Legacy diagnostic limits govern only
  that metadata surface. Existing Claude retention is unchanged by this integration.
- A display, REST or MCP lean view needs a full-content route or field at the same call
  site, such as `get_request_summary` beside `get_request_body`. Never silently omit items,
  clip content, add truncation markers or offer a preview without its full-body counterpart.
- Paginate complete rows; use scrolling or virtualization for display. A capped display
  requires a `*_truncated` flag and a full-body route when the evidence was retained.
  Expired or uncollected evidence must report that state rather than a fabricated empty body. MCP `select` is allowed
  because omitting the projection returns the complete result.

## System prompts

- Preserve the globally scoped prefix through the last `scope=global` block, including on
  the first request. Establish session rewrites on the first main-session request. Replay
  them later only when the incoming system matches the captured original; preserve a
  subagent's distinct system prompt instead of applying another session's rewrite.
- Keep already-forwarded `system[N]` blocks byte-identical. Put changing content in the
  messages tail; only static content may be appended as a new system block when establishing
  the session's rewritten prompt.
- Join `system_prompts.session_prompts.session_id` to `sessions.sessions.id`. Session UUIDs
  are external identifiers; content SHAs support dedup/debugging. Neither replaces that FK.

## Steering

- `crates/mike-features/src/steerer/note_policy.rs` owns note admission, limits and quiet periods.
  Producers of `steering.interventions` consult it and record its refusal reason codes.
- Render shared judge context as `SteererSection` through `dossier/render/`, not a private
  formatter. Live and replay verdicts use `note_policy::stop_before_quorum` in the same order.
- Follow `docs/STEERING_EXTENSION.md` when adding a steerer or dossier section.
