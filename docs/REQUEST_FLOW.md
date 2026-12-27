---
title: Request flow — mike
status: active
created: 2026-05-22
updated: 2026-12-27
summary: Runtime request flow for the proxy bind (:9988) and the inspect API (:9989 and :9990), including the ordered mutation stages, the single-write request capture, the SSE capture pipeline, the response-replacing branches, and the Remote Control relay.
---

# Request flow — mike

> Request-path audit 2026-11-06 against `crates/mike-features/src/proxy/handler.rs`, `crates/mike-features/src/proxy/engine/`, `crates/mike-features/src/pipeline/mod.rs`, and `crates/mike-features/src/weasel_intercept/`. Citations name a function, type or constant rather than a line number — grep the named symbol. Pair with [`STARTUP_FLOW.md`](STARTUP_FLOW.md) for what runs before the binds start listening, and [`SECURITY.md`](SECURITY.md) for the trust boundary the inspect API sits behind.

This doc maps the runtime behaviour of the proxy bind (`:9988`) and the inspect API (served on both `:9989` and `:9990`). Static call-graph tools cannot show this — axum routing is wired at runtime via `Router::route(...)`, and the SSE pipeline is dispatched through async channels, not through direct function calls.

## At a glance

- **Proxy bind** — `proxy_router` (`crates/mike/src/app.rs`) routes both `/v1/{*rest}` and `/v2/{*rest}` to one catch-all `proxy_handler`, which orchestrates `proxy::engine`: `accept` → `run_request_pipeline` → `forward_to_upstream` → `finalize_and_respond`. `run_request_pipeline` runs the eighteen stages of `pipeline::STAGE_ORDER` with the steerer drain spliced in the middle, then the composer, then the arrival step that reserves the request id and admits the session — and only then does `proxy_handler` send upstream. Header masking and captured-header caps apply only to the inspection projection; the inbound body size limit and ordinary forwarding-header rules still apply.
- **Ordered mutation stages** — `pipeline::STAGE_ORDER` (`crates/mike-features/src/pipeline/mod.rs`) is `filter`, `reminder_on_token`, `lazy_sections`, `recall_injector`, `lessons`, `memory_keeper`, `self_identity`, `workspace_briefing`, `agent_lessons`, `reminders`, `change_record_tail`, `code_findings`, `git_read_hint`, `steerer`, `repeated_notices`, `read_dedup`, `correction_thread`. `run_mutation_stages` (`proxy/engine/mutation_stages.rs`) loads the session's held-block record when it is not in memory and begins the request in it (`pipeline::held::begin`), executes `stages_before_steerer()`, then the steerer/mailbox queue drain, then `stages_after_steerer()`, then records the blocks the forwarded body carries (`pipeline::held::observe`). `pipeline::held::begin` also loads the session's current context (`state.current_context`) into `session_state::current` when it is not cached, within the same 300 ms budget, and `observe` keeps the SHA-256 of the compaction summary the body opens with, if any, for the capture step below.
- **Which project receives the request (#783)** — `RequestSignals` carries the working directory. Before applying project filters, lessons or recall, `run_mutation_stages` calls `extract::signals::prime_request`. A confirmed placement for that session UUID supplies the project, even when the working directory belongs to another project. On a cache miss the proxy reads the durable session placement alongside memo priming. Both share one 50 ms deadline, including when the memos are already warm.
- **First request from a direct client** — if registration has yet to commit and no durable placement is available, only global rules can apply. A matching folder alone cannot authorise project material. An absent or unresolved session, a failed read, saturation or expiry of the shared deadline leaves the request without project filters, project lessons or recall. A late result can benefit a later request. Clients that need project material on the first request should complete registration for the same session UUID before dispatch. For example, a session registered to A can receive A's matching lesson and recall from a folder in B. The capture hold described below only delays persistence.
- **Model-specific lesson delivery**. Claude and Codex use the model in the current request.
  A client asking for lessons may send an optional `model` string. On a new prompt an absent
  or ambiguous name leaves selection unchanged. After a tool call the same process can use the
  last known main request. [Model guidance](IMPROVEMENT_LOOP.md#when-a-model-needs-fewer-reminders)
  applies after the ordinary filters and leaves the space free when a hint stays back.

- **Session prime (temet-ai/mike#632)** — `prime_request` runs `state_store::prime_session` concurrently with placement resolution and `run_mutation_stages` prepares the body alongside both. A session the boot load primed (memos updated or lessons held in the last 24 h) returns at once; any other session is loaded in one statement (its unexpired `state.session_memos` rows `UNION ALL` its `memory.lesson_holdings` rows), overlaid with writes not saved yet. The stages then read the memos synchronously from memory and never wait on the database. A prime that times out leaves the session unprimed, counts `state_read_timeouts` and is tried again on the next request. tether's `/context` route (`session_context::post_session_context`) and its `/api/lessons/for-prompt` route (`lesson_delivery::post_for_prompt`) prime the same way at their start; those three are the entry points whose code reads a session memo synchronously. Workers prime with 2,000 ms, and the steerer and supply verdict reload their own kinds each pass because the lease can move between machines.
- **What each stage does on `Unknown`** — an unprimed session's per-session memos read `Read::Unknown`, never a false absent, and no stage adds a block on it: the `lessons` stage and tether's for-prompt route treat every lesson as held (`SessionHoldings::holds` answers held; for-prompt returns no lessons and no topic catalog and logs `lessons_state_unknown`); `workspace_briefing` records `workspace_briefing_state_unknown` and delivers no roster; `repeated_notices` records `repeated_notices_state_unknown` and leaves the body as it is; the agent lessons count as already given; a steerer reminder is delivered with `DeliverWakeThrottled` (no wake); `self_identity` decides from `client_stages::DECLARED` and the held blocks as for a primed session, because it reads no memo; the `filter` stage sees no replay and not unfiltered, so it takes its `recover` path (filters again and captures a new replay), as after a restart before #632. The next request primes again, so an unknown delays a block by one request at most.
- **One write per request** — `capture::insert_stub_and_mint_id` fires inside `capture_and_register` **before** the upstream request is built, but it writes no `requests.requests` row: it reserves the request id, holds the row's place in the row gate and admits the session. The request stays in the `RequestStore`, with its stream blocks, until it completes or aborts. `snapshot_terminal` then calls `capture_retry::record` → `PersistHandle::record_request`, one transaction that INSERTs the row with every column final. Nothing UPDATEs it afterwards.
- **One response-replacing branch** — `forward_streaming` (`proxy/response/streaming.rs`) buffers the SSE stream only when `weasel_armed`. Weasel cuts the model's answer at a forbidden phrase and re-asks upstream; the *second* upstream answer continues the client's message.
- **agent_instances capture** — `record_request` plans the request's own instance inline, and after the write `snapshot_terminal` calls `create_instances_for_dispatches` (Phase 14) on orchestrator primary turns to create `agent_instances` rows and back-fill unbound sub-agent requests.
- **Async capture pipeline** — the SSE parser task accumulates events, updates the in-memory `InterceptedRequest`, flushes terminal metadata to `requests.requests` and `responses.responses`, and Postgres `NOTIFY proxy.row_changed` propagates to the inspect bind via the LISTEN task spawned at startup.
- **Inspect API `/api/*`** — REST + WebSocket, mounted on the inspect bind (`:9989`) and merged into the SPA bind (`:9990`) by `spa_router`. Reads use Postgres, including inline request bytes, normalized messages/tools and sent patches, and response content blocks. Compacted requests and streamed responses can be reconstructed; see the fidelity notes below. WebSocket subscribers receive `ProxyEvent::*` from the same channel that the capture pipeline feeds. There is no authentication on either bind; see [`SECURITY.md`](SECURITY.md).
- **Remote Control** — `/v1/code/sessions/cse_*` is recognised before the ordinary pipeline and handled by `proxy/remote_control/`, which captures the channel traffic and can splice a synthetic user-turn SSE frame into a live reply stream.

## Animated

Three looping diagrams walk the parts of this flow that are easiest to misread: the stages that can rewrite a request, the two capture writes, and the gated forwarder. They sit in the sections below and play wherever this page is shown. [`animations/mike-in-motion.html`](animations/mike-in-motion.html) has the same scenes with controls, where each stage can be armed and disarmed and each response scenario played; open it in a browser from a checkout.

## Mermaid

```mermaid
flowchart TB

  %% ─── Proxy bind /v1/* and /v2/* ───────────────────────────────────────
  subgraph Proxy[":9988 — proxy_router  /v1/{*rest} · /v2/{*rest}"]
    direction TB
    R0([Client request]) --> R1
    R1["proxy_handler\nproxy/handler.rs"]
    R1 --> R1a["engine::accept"]
    R1a --> R2{"body within\nmax_request_body_bytes?"}
    R2 -- "no" --> R413(["413\npayload_too_large"])
    R2 -- "yes" --> R2a{"remote_control::recognise\n/v1/code/sessions/cse_* path?"}
    R2a -- "yes" --> RC1["remote_control::capture::forward_and_capture"]
    R2a -- "no" --> R2b{"canonical session-id header?"}
    R2b -- "no" --> RNC(["sessionless::forward_and_capture\nrequests.sessionless_requests"])
    R2b -- "yes" --> R3["RequestSignals::from_parts_and_body\nmodel · streaming · tools · system_prompt\nturn_origin · subagent_persona · cwd"]
    R3 --> R4["capture headers\nMAX_HEADERS · MAX_HEADER_BYTES\nmask sensitive · NOT applied to forwarded"]
    R4 --> R5["stored_body = original inbound bytes"]
    R5 --> R6["engine::run_request_pipeline"]
    R6 --> Prime["prime_request · placement and memos share 50 ms"]
    Prime --> R6a["run_mutation_stages — stages_before_steerer()\nfilter · reminder_on_token · lazy_sections\nrecall_injector · lessons · memory_keeper · self_identity\nworkspace_briefing · agent_lessons · reminders\nchange_record_tail · code_findings · git_read_hint"]
    R6a --> R7b["steerer::stage::drain\nsteerer + mailbox reminder queue"]
    R7b --> R6c["stages_after_steerer()\nrepeated_notices · read_dedup\ncorrection_thread"]
    R6c --> R8["guards::compose_and_guard\ncompose_prompt::stage::run\n+ cache-scope tripwire"]
    R8 --> R8c{"capture admission\nthrottled by memory pressure?"}
    R8c -- "yes, and body unmutated" --> RNC
    R8c -- "no" --> R9["capture_register::capture_and_register\nbuild InterceptedRequest · status = Pending"]
    R9 --> R9b["capture::insert_stub_and_mint_id\nreserve request id · admit session\nno requests row yet"]
    R9b --> R10["engine::forward_to_upstream\nbuild URL · filter headers · send\nrecord HISTOGRAM_UPSTREAM_LATENCY"]
    R10 --> R11["engine::finalize_and_respond"]
    R11 --> R13{content-type?}
    R13 -- "text/event-stream" --> R14{"weasel_armed?"}
    R13 -- "json or other" --> R15["buffer upstream response\n429/500/529 byte-identical\ncomplete_non_streaming → snapshot_terminal"]
    R14 -- "no" --> R16["plain tee → channel\nspawn run_parser + spawn_store_updater"]
    R14 -- "yes" --> R17["run_buffered_forwarder"]
    R16 --> R18([Response to client])
    R15 --> R18
    R17 --> R18
    R16 -.parser side-effect.-> SideStore
    R17 -.gated forwarder.-> Weasel
  end

  %% ─── Gated-forwarder path ──────────────────────────────────────────────
  subgraph Weasel["run_gated_forwarder (weasel_intercept armed)"]
    direction TB
    W1["SseFramer splits upstream bytes into frames\nall bytes also go to parser_tx for capture"]
    W1 --> W3{StreamGate::admit}
    W3 -- "Forward" --> W4["frames → body_tx → client, as they arrive\nnewest text held by a few characters"]
    W3 -- "Cut::Word" --> W5["correction::run_weasel_correction\nbuild correction body from the text so far"]
    W5 --> W6["close the client's open block\nreserve follow-up request id\ninsert follow-up InterceptedRequest\n(held in memory, no row yet)"]
    W6 --> W8["mark_intercepted on original request\nintercepted=true · correction_request_id"]
    W8 --> W9["send follow-up upstream\nrest of the first answer drains to capture"]
    W9 --> W10["spawn_stitched_tee → body_tx\nspawn run_parser + spawn_store_updater"]
    W10 --> W4b([Second upstream answer continues the same message])
    W4 --> W4c([Original stream → client])
  end

  %% ─── Async side-effects driven by the SSE parser ──────────────────────
  subgraph SideStore[Capture pipeline async]
    direction TB
    S1["sse::parser::run_parser"] --> S2["accumulate text · parse events"]
    S2 --> S3["update InterceptedRequest in store\nspawn_store_updater"]
    S3 --> S3a["stream blocks, tool uses and dispatches\nheld on the request in the RequestStore\n(nothing written yet)"]
    S3a --> S4["snapshot_terminal at terminal event\ncapture_retry::record → record_request\none transaction: the request row, held blocks,\nresponse body · headers · diagnostics · turn rows\nstore/terminal_snapshot.rs"]
    S4 --> S4a["create_instances_for_dispatches\n(Phase 14 agent_instances)"]
    S4a --> S5["NOTIFY proxy.row_changed"]
    S5 -.->|via db_listener| S6["event_tx broadcast → ProxyEvent::RowChanged"]
    S6 -.->|/api/ws subscribers| Inspect
  end

  %% ─── Inspect API /api/* + /api/ws ─────────────────────────────────────
  subgraph Inspect[":9989 inspect_router · :9990 spa_router (same /api/* routes)"]
    direction TB
    I0([REST or WS client]) --> IHG["host_guard middleware\nHost/Origin allow-list — NOT authentication"]
    IHG --> I1{path}
    I1 -- "GET /api/health" --> Ihealth["api::handlers::health"]
    I1 -- "GET /api/requests" --> Ilist["list_requests"]
    I1 -- "GET /api/requests/{id}" --> Iget["get_request — captured / reconstructed"]
    I1 -- "GET /api/sessions/{id}" --> Isess["get_session"]
    I1 -- "PATCH /api/sessions/{id}/pin · /ttl" --> Ipin["session pin / ttl mutators"]
    I1 -- "/api/ws" --> Iws["WebSocket\nsubscribe to event_tx\npush ProxyEvent::*"]
    Ilist --> IDB[(Postgres — requests.*, sessions.*, tools.*\nbodies are bytea columns)]
    Iget --> IDB
    Isess --> IDB
    Iws --> EvBroad((event_tx broadcast))
  end

  %% Cross-bind link: capture writes feed inspect reads
  S6 -.-> EvBroad

  classDef ok fill:#e6f4ea,stroke:#137333,color:#0d2e1a;
  classDef warn fill:#fce8e6,stroke:#a50e0e,color:#3c0d0d;
  classDef io fill:#e8f0fe,stroke:#1a73e8,color:#0b2858;
  class R413 warn;
  class R0,R18,I0 ok;
  class IDB,EvBroad,SideStore io;
```

## Mutation gates and default behaviour

![Animated pipeline: a request passes twelve of the eighteen stages and the composer (the drawing predates the others, which idle in this example); recall_injector, reminders, the steerer drain and read_dedup are armed in this example and add to the forwarded body, while the captured stored_body never changes](animations/mutation-stages.svg)

Request-body mutation is opt-in through feature toggles, settings or operator-authored rules and compositions. A fresh configuration with no rules, queued messages or recognized hook tokens forwards the body unchanged. The shared steerer/mailbox drain is an exception to a blanket “every stage has an off toggle” description: it runs on eligible primary requests and can deliver explicitly authored mailbox messages independently of the steerer feature toggle. The gates below describe the implementation. Requests marked `x-mike-client: prompt-assistant` bypass the mutation stages and composer through `mutation_exempt`.

Header masking and the per-pair `MAX_HEADERS` / `MAX_HEADER_BYTES` caps apply only to the **inspection projection** in `InterceptedRequest.request_headers` — forwarding uses `proxy::headers::filter_request_headers`, which strips hop-by-hop headers and `Content-Length`, rewrites `Host`, and requests `Accept-Encoding: identity`. Credentials are forwarded rather than inspection-masked. The request body sent upstream is whatever the last stage to fire produced.

Where each gate lives — some stages answer `enabled()` from the resolved session toggles, others return `true` and re-check their own toggle or config inside `apply`:

| Stage | Gate | Default |
|---|---|---|
| `filter` | operator-authored rules in `FilterConfig` (DB-backed) | no rules |
| `reminder_on_token` | stage always runs; live toggle enables resolution | resolution off; recognized hook tokens are still stripped |
| `lazy_sections` | lazy sections in `FilterConfig` | none defined |
| `recall_injector` | `recall_injector` toggle | off |
| `lessons` | `reminders.inject_lessons`, session own lane, not a tool loop | off |
| `memory_keeper` | `memory_keeper` toggle, session own lane, not a tool loop; stands aside while tether holds a late answer carrying a card (`memory_keeper_client_take_pending`, checked first), when tether or the mod served the session, or when the body already carries a `[keeper:…]` card that the supply hold does not know; a card supplied at one prompt is held for the next ten (#737) | off |
| `self_identity` | `self_identity_reminder`, session own lane, not a tool loop; stands aside while tether holds a late `/context` answer carrying the block (`self_identity_client_take_pending`, checked first; temet-ai/mike#631) | off |
| `workspace_briefing` | `workspace_briefing`, session own lane, not a tool loop; stands aside while tether holds a late answer carrying a briefing or identity block (`workspace_briefing_client_take_pending`) | off |
| `agent_lessons` | `agent_lessons` toggle, Subagent turns only | off |
| `reminders` | `reminders` toggle and session own lane | off |
| `change_record_tail` | `change_record_tail` toggle, session own lane, not a tool loop; declines for a session whose client serves it (`change_record_tail_served_by_client`) and for template seats | off |
| `git_read_hint` | `change_record` toggle and session own lane; declines for a session whose client serves it (`git_read_hint_served_by_client`) and for template seats | off |
| `steerer` | drain runs on Primary/PrimaryFirst, but not on Claude Code's "stepped away" recap or its compaction request: the session never sees what those carry, so mail and steers wait for the next turn; reminder producers have their own gates; delivery checks source policy, staleness and mailbox claims | autonomous steering off; explicit mailbox delivery does not require it |
| `repeated_notices` | `repeated_notices` toggle and session own lane | off |
| `read_dedup` | session own lane; `compression_dedup.enabled`, read inside `apply` | off — measures only, forwards byte-identical |
| `correction_thread` | always on | on |
| composer | `composition_enabled` boot config | off |

“Session own lane” means Primary/PrimaryFirst with no `x-claude-code-agent-id` (`pipeline::is_session_own_lane`). On a thread continuation (`thread.type = "continue"`) the body carries only the new messages. Stages that need the reply the request continues read `StageBody::continued_reply()`, looked up in memory by `previous_message_id` (`recall_injector`, `lazy_sections`, `git_read_hint`, `read_dedup`, and the R1 thinking guard); `lessons` and `memory_keeper` take the operator's earlier prompts from the session's captured main-lane requests; `agent_lessons` and `reminders` need nothing earlier. `memory_keeper`, `self_identity` and `workspace_briefing` ask the held-blocks record whether their block is already in context, and stand aside with `*_record_unknown` on a continuation the record does not know (see ARCHITECTURE §4.8; temet-ai/mike#612, #618). The drain makes no model call: steerers are judged in the background (at `response`, `user_prompt` and `turn_end`), and a verdict that fires is queued and delivered by the next drain. Eligible reminder producers may also use Remote Control delivery and leave the body unchanged.

How each one rewrites, when it does fire:

The filter, lazy sections, reminder-on-token and read dedup edit a `serde_json::Value`, then `wire::splice::splice_edit` turns the difference into byte splices of the changed leaves, members and array items. Bytes outside those edits keep the client's key order and spelling ([#706](https://github.com/temet-ai/mike/issues/706)). In an array that lost or gained items, each edited item is matched to the original it shares most bytes with, so it keeps its own layout (`wire/splice_align.rs`). When the splice cannot place an edit (a duplicate key, or items that moved within a long changed stretch), the stage leaves the body unchanged and records `<stage>_unspliceable`. The appender and the other stages below use their own byte-splice paths. Lazy sections, reminder-on-token and read dedup also stand aside with `<stage>_before_thinking` when a splice lands at or before the last message carrying a thinking block, in `system` or `tools` while any thinking exists, or anywhere when the continued reply carries thinking (`wire::splice::ThinkingFence`).

- **filter** `Rewrote` — splices the changed blocks; `filter_unspliceable` when it cannot. The text-block walker excludes thinking blocks; it has no thinking fence, since the rules edit the same bytes on every request.
- **`lazy_sections`** — splices the stripped section and any re-injected reminder; `lazy_sections_unspliceable`, `lazy_sections_before_thinking`.
- **`recall_injector`**, the reminder stages (`lessons`, `self_identity`, `workspace_briefing`, `agent_lessons`), **`reminders`**, **`change_record_tail`**, **`git_read_hint`** and **`memory_keeper`** — append a block to the last user message through `reminders::appender`, which splices it into that message's content span, always after the last assistant message. When the span cannot be found the appender refuses (`injection::Refusal::Unspliceable`) and the stage records `<stage>_unspliceable` (`recall_unspliceable`, `memory_keeper_unspliceable`); there is no whole-body fallback.
- **steerer drain** — appends through the same appender via `reminders::inject::inject_system_reminder`; a reminder it cannot splice is requeued and the stage records `steerer_unspliceable`. What the drain appended travels with the request as `engine::carried::CarriedReminders`. When upstream answers 2xx the delivery stands. When upstream refuses the request, cannot be reached, or the client leaves before upstream answers, the mail in it is handed back (`hand_back_refused_mail` clears its claim and its sent stamp) and taken out of the injected-block replay record, so the session's next request carries it once. After a 400, 413 or 422 the request's own content was refused, so its mail leaves the queue and is not appended to a later prompt; with `mailbox_redelivery` on it is queued again only when mike restarts. It stays in the replay record of its message, so a request that sends this message again carries it: Claude Code does that by itself within seconds after most such refusals. A reminder that one of the new messages already carries is not appended again: when Anthropic refuses a request, its reminders go back in the queue, and the same message sent again has them put back by `injected_replay`. The stage settles these before the cap on mail per turn and before it asks whether a steer is still current, because the model gets them either way; it records `steerer_already_in_message` and the reminder is confirmed with that request. A steer or another reminder goes back to that queue in each of these cases, also when no answer came at all.
- **`repeated_notices`** — `rewrite_forwarded_only`. It decodes only the texts that hold a notice, removes the later copies, and writes that one JSON string back in place, so every other byte of the body is the client's. It reads system and user text, and the reminder blocks Claude Code appends after a tool's output; it never changes what a tool printed, an assistant turn, or what a person typed. From a message the operator sent mid-turn it removes only Claude Code's closing sentence, and only when that sentence is the last line of a block that opens with Claude Code's lead-in; the operator's words and the lead-in stay. A request that carries the whole conversation is judged by what it holds, so the first copy always stays and the earlier part is sent the same on every request (the prompt cache holds). A request that only continues a thread (`thread.type = "continue"`) carries no history, so mike remembers per session, in memory, which notices it has already forwarded; a restart or a new thread without the notice lets one more through. Capture stores each rewritten message as a `requests.sent_messages` row on every request that carries it, reusing the predecessor's `messages.messages` row when the rewrite is the same (`sent_content/live.rs`).
- **`correction_thread`** — `rewrite_forwarded_only`, always on (`weasel_intercept/thread_stage.rs`). A thread continue (`thread.type = "continue"`) whose `previous_message_id` names an answer mike finished with a weasel-correction follow-up is sent with the follow-up's message id instead (the last one, when follow-ups chain). The client saw one answer under the first id, but the server holds that message as the answer cut at the phrase, and the rest of the answer in the follow-up. Only `previous_message_id`'s value changes. The lookup is in memory first, then `PersistHandle::followup_answer` after a restart. A follow-up that never got a message id is logged as `thread_followup_unanswered` and the request goes out unchanged.
- **`read_dedup`** — `rewrite_forwarded_only`, so the stored audit copy stays the client's bytes while the forwarded body carries the stub. A stub names an earlier read the model still has: a whole body drops index entries it no longer carries, and a request sent again never matches its own reads. A continuation does not say what its thread carries, so after a rewind inside a thread a stub can still name a read on the branch that was left. A subagent's requests are never rewritten; its edits do end the session's entry for the file.
- **composer** (`template` mode) — the one byte-order-safe rewrite: `compose_template` finds `system[2].text`'s JSON-encoded form inside the raw body bytes and substitutes it in place, so every byte outside that one string-value range survives untouched (preserves surrounding serialization and `cache_control` placement; changing prompt text can still change cache identity).

A `verify_global_cache_scope_tripwire` in `proxy/engine/guards.rs` logs an `error!` whenever a fired stage breaks the global cache-scope prefix, so a rewrite that would invalidate the prompt cache is visible in the log rather than silent.

### Capture, reconstruction and uncaptured paths

`stored_body` keeps the inbound request bytes before any mutation. The persisted original and sent views are distinct, but storage is not an eternal raw-wire archive: compaction can remove inline request bytes after preserving the envelope, canonical messages and tool definitions, and the read path marks reconstructed bodies. The sent view is stored as content: `requests.requests.sent_envelope` (the sent body without its messages, and without its tools when they are unchanged) and `requests.sent_messages` rows for the messages mike changed, written in the capture transaction from the in-memory bodies and rebuilt without `request_body` (`sent_content/`). Rows captured before that keep legacy `filtered_request_body` or byte patches into `request_body` (`sent_patch_*`), read only while a row has no content-level sent data. Streamed responses are assembled from `responses.stream_blocks`, with `stream_blocks_gapped` marking missing capture blocks. Do not infer byte-for-byte SSE capture from a complete rendered response.

**No canonical session id.** When `RequestSignals::from_parts_and_body` fails with `SessionIdMiss::{Missing, Malformed, NonUtf8}`, `engine::accept` calls `proxy::sessionless::forward_and_capture` and increments `proxy_sessionless_requests_total` with the miss reason. The request is forwarded unchanged. With persistence available, the accepted request body and metadata are asynchronously recorded in `requests.sessionless_requests`; response bytes are teed as observed. A response exceeding a positive `max_response_body_bytes` cap is refused whole for storage, without truncating forwarded traffic; zero is unlimited. Error or aborted streams can retain only the observed bytes. Captured headers use name-based masking, not body/query redaction. This path arrived in #185; alpha.5 instead forwarded it uncaptured. Missing session history therefore does not prove no storage. Claude Code's control-plane calls take this path: `/v1/mcp_servers`, `/v1/design/mcp`, `POST /v1/code/sessions` and `/v1/ultrareview/quota`.

One ingress path intentionally forwards without a capture row:

1. **Memory pressure.** `guards::evaluate_capture_admission` checks `state.is_capture_admission_throttled()`; when the cap manager has throttled capture admission and the body was **not** mutated by any stage, the request is forwarded without capture (`uncaptured_requests_total{reason="capture_throttled"}`). A request that *was* mutated is captured anyway, and logs `capture_throttle_override_total` — the proxy will not hide traffic it changed.

## Request capture: one write per request

> **Historical diagram (before [#752](https://github.com/temet-ai/mike/issues/752)).** It shows a stub insert before forwarding. The current Claude capture path writes the request row once, at completion or abort.

![Historical two-phase capture: a stub insert followed by a terminal snapshot](animations/two-phase-write.svg)

A captured request is INSERTed into `requests.requests` exactly once, when it completes or aborts, with every column final: status, `completed_at`, `request_number`, `predecessor_request_id` and `predecessor_rule_id`, `agent_instance_id`, `operator_turn_id`, `intercepted`, `correction_request_id`, `sent_envelope` and `sent_message_count`. Nothing on the capture path UPDATEs the row afterwards. There is no stub insert and no `Pending` or `Streaming` row. Two steps bracket forwarding:

1. **Arrival** (`capture::insert_stub_and_mint_id` → `RequestStore::capture_request_stub` / `insert_request_stub_to_db`, `crates/mike-base/src/store/request_stub.rs`): fires inside `capture_register::capture_and_register`, which runs at the end of `run_request_pipeline` — that is, **before** `proxy_handler` calls `engine::forward_to_upstream`. It writes no request row. It:
   - links the thread;
   - reserves the request id from `requests.requests_id_seq` through an in-memory block allocator (`PersistHandle::reserve_request_id`, `persistence/request_ids.rs`, 64 ids per `nextval` batch), which is the `RequestId` used for the rest of the flow;
   - holds the request's row in the row gate (`persistence/row_gate.rs`);
   - admits the session (`admit_capture_session`, `persistence/request_admission.rs`): it creates or finds the sessions row through `session_tree::admit`, sets `last_status` to `'Pending'`, and does the new-session set-up (the session's first-sight facts and first context row, temet-ai/mike#626, [`ARCHITECTURE.md` §18c](ARCHITECTURE.md#18c-session-state));
   - gives the request its send-order number from the session's live state (`SessionMeta::next_request_number`, seeded once per process from `max(request_number)`).

   If no id can be reserved the request gets a fallback id and is deferred (the `capture_retry` ledger); its write reserves a real id at completion. Persistence disabled leaves a fallback id and no durable capture.

   The admission statement also writes the session's `client`, `client_version` and `model` when the request is on the session's main lane (turn origin `primary` or `primary_first`, no agent id) and was created after the request whose facts are stored (`request_facts_at`).

   Right after the id is minted, `capture_register` calls `Pending::bind`, which renames the request in the held-block record and returns a `BindOutcome { starts_context, continues }`. `starts_context` is true when the body opened with a compaction summary the session's current context does not hold; `bind` then caches a context that began when the held stage first saw the request and spawns `PersistHandle::record_proxy_compaction`, which writes the `state.session_contexts` row and reconciles it with any client report. `continues` is true for a thread continuation. Both go to the supply writer (`lesson_delivery/supplied.rs`, through `SupplyCapture`) with the proxy's injected lessons and recall topics. It writes `memory.supplied_items` rows for lessons, cards and topics (`item_kind = 'topic'`; mod and tether topics are read from the body by `client_topics::topics_of`). A client lesson or topic is recorded only from the messages the request adds (those after its last answer, or all of them on a continued thread), so the history of a session started as a copy of another one records nothing (#1048). It is recorded once per context, except that a request that starts a context or continues a thread records every client item it adds, unless an earlier request of the same operator turn has it.

2. **Completion** (`RequestStore::snapshot_terminal` → `capture_retry::record` → `PersistHandle::record_request`, `persistence/request_record.rs`): fires when the SSE parser emits a terminal event or when `complete_non_streaming` finishes. While the request was in flight it lived in the `RequestStore`: stream blocks are held on it (`InterceptedRequest::stream_blocks`, `HeldStreamBlock` with `arrived_at`), and tool uses and agent dispatches are not written live. One transaction then:
   - admits the session and locks the session's request numbering;
   - plans the inline agent instance (`plan_inline_agent_instance`; a new instance gets its id from `agents.instances_id_seq` and is inserted after the request) and the message bridge and predecessor (`plan_message_bridge`);
   - decides the operator turn (`request_record_turn.rs`): the turn inherited from the request's facts (`turn_lifecycle/inheritance/inherited_turn_for.sql`), else close, open or attach for a completed request, or the abort rules for an aborted one; a new turn's id comes from `memory.operator_turns_id_seq`;
   - INSERTs the request row;
   - writes the instance, then the dependent rows (system prompt, tools, messages, sent messages, deltas, tool uses and dispatches, the held stream blocks, tool results, work items, worker producer ids, prompt lane), the `responses.responses` row (the SSE body is assembled inside the same transaction), diagnostics, the error row and the turn rows.

   Migration `20261229100000_requests_turn_and_instance_fk_deferred.sql` makes `requests_operator_turn_id_fkey` and `requests_agent_instance_id_fkey` `DEFERRABLE INITIALLY DEFERRED`, so the request can name a turn or instance inserted after it in the same transaction.

**Retry and loss.** A temporary failure of the write is retried by `capture_retry` (1 s doubling to 60 s, giving up after 30 minutes); `/api/health` counts waiting and unrecorded captures. A refused write is counted as unrecorded.

**Held subagent requests.** A subagent request with an agent id whose dispatch is not yet known is held in memory (`RequestStore::hold_for_dispatch`, `store/held_requests.rs`) until a later request in the session resolves its dispatch, at most 10 minutes (`HOLD_LIMIT`), or until shutdown. Past the bound it is written with no turn, and the existing `reconcile_dispatch_results` UPDATE fills the turn later.

**Requests of a session not yet placed** (mike#763). A new session's first request is often Claude Code's startup quota probe, which carries no system prompt and so no working directory; the hook or passive registration that places the session arrives a few seconds after it completes. For a Claude Code request (`user-agent: claude-cli/…`; other clients do not register their sessions, so nothing would come to place them): while the session is `unresolved`, has no `workspace.session_registrations` row (or a registration in this process is still placing it) and was first seen under 60 s ago (`PLACEMENT_WAIT`), `record_request` returns `Recorded::HeldForPlacement` and `RequestStore::hold_for_placement` (`store/placement_held.rs`) keeps the request in memory. One waiter per session writes the held rows, in created order, when the registration or `place_session_at` finishes (the `Placing` guard in `persistence/placement_hold.rs` wakes it) or when the 60 s run out, and `write_open_requests_at_shutdown` writes them at shutdown. The row is then written once, with the placed project, so placement has nothing to repoint. A successor whose predecessor is held for placement joins the same hold at once instead of waiting the 30 s predecessor wait. The hold is on only for the proxy's handle (`seed_persistence` calls `hold_unplaced_requests`). Placement still repoints rows written before it (`repoint_placed_requests`, its own statement, which logs "placement repointed request rows" when it changes any); operator assignment, location replacement, machine merges and the backfill keep `repoint_requests`.

**Writes that name an in-flight request** wait for its row through the row gate (`PersistHandle::after_request_row` / `defer_until_request_row`): prompt-kind classification and its origin update, steering sent, trigger and delivered stamps, the mailbox sent link (the message is stamped sent at once, the request link waits), push-carrier stamps, lesson injections, supplied items, proxy compaction contexts, response intercepts, intervention trigger ids, the intercept marker (`mark_intercepted`) and the response hook (memory harvester).

**Abort.** `close_aborted_request_in_db` writes the row once with error status and the cause's message ("client cancelled", "stream aborted", "upstream failed before a response", "proxy shut down during the request"). No `Pending` row is written, so there is nothing to sweep at boot; `Pending` rows from before this change stay as they are. On graceful shutdown `drain::finish_captures` (`crates/mike/src/serve/drain.rs`) attempts to persist held captures, waits up to 30 s for running streams to end and be recorded whole, and then `RequestStore::write_open_requests_at_shutdown` writes still-open captures as aborted. A hard stop can lose captures that were still in memory.

**Reading an in-flight request.** `GET /api/sessions/{id}/requests` (`session_detail.rs`) and `GET /api/requests` (`request_summary.rs`, `list_requests`) merge in the session's in-flight requests from the `RequestStore` (`crates/mike/src/api/handlers/in_flight_requests.rs`): first on the first page for descending order, at the end of the last page for ascending. The stream chunks endpoint and the accumulated text read the held blocks for a request whose row is not written yet. `get_request` reads memory first.

`insert_request_initial` (`IdMode::Ensure`) and `snapshot_request` remain for the repair and backfill paths and tests; `STAMP_IN_SEND_ORDER` applies only on that path.

A follow-up request minted by the gated forwarder follows the same pattern: it is reserved and held in memory inside `correction.rs`, and written once when its own `spawn_response_tee` store updater reaches the stream's end.

## The gated forwarder: how a reply gets cut and continued

![Animated diagram of a weasel-intercept hit: the stream is buffered and scanned, Hit discards the buffer, a correction request with a fresh RequestId goes upstream, and the second answer is what Claude Code sees](animations/answer-replaced.svg)

`forward_streaming` (`proxy/response/streaming.rs`) decides between a plain tee and the gated forwarder from one predicate:

```rust
let weasel_armed = session_toggles.weasel_intercept
    && !session_toggles.weasel_intercept_forbidden_words.is_empty();
let body_may_be_replaced = weasel_armed;
```

Weasel intercept therefore needs **both** the `weasel_intercept` toggle on at [`/settings`](http://localhost:9990/settings) and a non-empty forbidden-words list. It is not on by default, and no TOML file is read at boot — the runtime config source of truth is `/settings`.

When armed:

1. `weasel_intercept::run_gated_forwarder` sends every upstream chunk to `parser_tx` for capture, and splits it into SSE frames (`frames::SseFramer`).
2. Each frame goes through `gate::StreamGate::admit`. Thinking, tool calls, pings and the message's start and end are forwarded at once. Text is forwarded too, except the newest `longest phrase − 1` characters, which stay back until newer text shows they cannot begin a listed phrase. With no listed phrase nothing is held.
3. A reply that ends without a listed phrase has reached the client byte for byte.
4. On **`Cut::Word { word, text, kept, kept_frame }`** — `correction::run_weasel_correction`. A listed phrase completed. No frame carrying any part of it was sent, and the held frames never are.
   - The forwarder sends `kept_frame`, one `text_delta` for the open block carrying the held text before the phrase, so the client has exactly `kept`, then closes that block with a `content_block_stop` of its own.
   - A correction body is built from the original body + an assistant turn holding `kept` with trailing whitespace trimmed + the configured `correction_prompt` (by default: continue from where it was cut, without the phrase), and sent to the same upstream URL.
   - A follow-up `InterceptedRequest` with a fresh `RequestId` is created and held in memory; its row is written once at completion.
   - The original request is marked `intercepted = true` and `correction_request_id = <new id>` in the in-memory store at once and in the DB via `mark_intercepted`, which waits for the original's row (the row gate).
   - `followup::spawn_stitched_tee` forwards the **second** upstream answer to `body_tx` and to a new parser + store-updater pair for its own capture. `stitch::Stitcher` drops its `message_start`, renumbers its content blocks to follow the ones the client has, and drops the continuation's leading whitespace when `kept` ended in whitespace, so the reader sees one reply: the text up to the phrase, then the model carrying on without it.
   - The rest of the first answer is read to its end in the background (`capture_the_rest`), so its capture is complete. Nobody reads it, so a stop of mike ends it at once and stores what arrived as "stream aborted". That does not close the operator turn: the request is marked `intercepted`, and the turn goes on with the correction.
5. If the second request cannot be built or sent, or upstream refuses it, the client's message ends with an SSE `error` event. The first answer cannot be put back, because its opening has already been sent.

When the client goes away, the answer it was reading, the first or the correction, is closed upstream at once (`reader::next_while_read`), as the plain tee does, and what arrived is stored as "stream aborted". A correction that upstream had not begun to answer is stored as "client cancelled". A stop therefore waits only for answers somebody still reads.

A buffered (non-streamed) response is not scanned; see `evidence::note_unscanned_buffered`.

## agent_instances capture (Phase 14)

After `record_request` writes an orchestrator primary turn's row (`turn_origin == "primary"` or `"primary_first"`), `snapshot_terminal` calls `persist.create_instances_for_dispatches(&req.session_id)` (see `store/terminal_snapshot.rs`). By then every `subagent` and `workflow_subagent` request already has its `agent_instance_id`, set when the request was written (`store/persistence/agent_instance_capture.rs`: the linked predecessor's instance, else the instance with the same session, `claude_code_agent_id` and turn origin, else an unclaimed instance for the persona, else a new one, linked at once when its dispatch's result has arrived). The job links each undispatched `subagent` instance to the Agent dispatch whose `worker_producer_id` equals its first request's `claude_code_agent_id` (`dispatch_instances/create_for_session.sql`, view `agents.instance_dispatch_pairs`); `agents.instances.dispatch_id` is NULL until then. Soft-fails on DB error (WARN + continue) so it never aborts the hot path.

## Remote Control: the other way a turn reaches the model

`/v1/messages` is not the only path into a session. Claude Code's Remote Control channel talks to `/v1/code/sessions/cse_<id>/<suffix>`, and `engine::accept` recognises that prefix (`remote_control::recognise`, `PATH_PREFIX = "/v1/code/sessions/"`, `ID_PREFIX = "cse_"`) *before* the ordinary pipeline, handing the request to `remote_control::capture::forward_and_capture` instead. Note that `proxy_router` also routes `/v2/{*rest}` to the same `proxy_handler`, so a v2-prefixed client is proxied by the same code.

Two halves live under `crates/mike-features/src/proxy/remote_control/`:

- **Relay and capture** (`capture/`, `relay.rs`, `streams.rs`) — forwards the channel call upstream and records a `CapturedCall`: method, path, endpoint label, HTTP status, request and response bodies with their sha256 and sizes, and each classified SSE payload as an ordinal row. `ReplyStreams` holds a sender per open `cse_id` so a live reply stream stays addressable.
- **Inject** (`inject.rs`) — the half that can reach the model without touching `/v1/messages` at all. `client_event` builds an SSE frame `event: client_event` whose payload is a `{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<reminder>"}]}}` object — the shape Claude Code expects for a user turn — carrying the reminder text. `push_reminder` finds the most recently opened channel with a live sender, reserves an injection row (`reserve_remote_control_injection`), and hands the frame to the relay, which splices it into the live stream only at an SSE frame boundary (`Boundary::can_insert` in `relay.rs`, so a frame is never inserted mid-event).

`deliver_or_enqueue` tries a permitted Remote Control push and otherwise queues request-time fallback. Mailbox messages give an active MCP channel listener precedence: `push_reminder` skips Remote Control when that listener is live, and the mailbox drain also avoids duplicate channel delivery. Other reminder sources keep their own delivery policies. Delivery is confirmed out of band — the client `POST`s `/worker/events/delivery`, and `record_delivery_ack` matches the returned event ids back to the injection rows. A steerer push that is not acked within `STEERER_PUSH_ACK_GRACE` (10s) is released and requeued for request-time delivery.

The consequence for inspection: a reminder can arrive at the model with the session's `/v1/messages` bytes completely unchanged, so a diff of captured request bodies will not show it. Remote Control delivery is recorded in `remote_control.injections`; MCP channel mailbox delivery has its own claim/acknowledgement lifecycle (see [`MCP_BRIDGE.md`](MCP_BRIDGE.md)). WebSocket upgrades routed through `proxy-forward` bypass capture; the Remote Control flow described here is HTTP/SSE.

## Inspect-side reads serve from Postgres

Terminal traffic reads use Postgres through `store/persistence/rehydrate/`. `requests.requests` holds request bytes/envelopes, normalized message and tool tables support reconstruction, and `responses.responses` plus `responses.stream_blocks` hold response data. The in-memory `RequestStore` stages active captures; a successfully snapshotted entry is removed. Operational APIs can still read live process state, so “every inspect endpoint is a direct DB read” is too broad. Body endpoints distinguish original/reconstructed content rather than promising that all stored bodies are raw wire bytes.

These same routes are reachable on two ports. `app.rs`'s `spa_router` is `inspect_router(state).merge(spa::spa_router())`, so `:9990` serves the whole `/api/*` surface alongside the embedded SPA, and `:9989` serves it alone. `api::host_guard` middleware wraps the router in both cases: a Host/Origin allow-list (`inspect_allowed_hosts` / `MIKE_INSPECT_ALLOWED_HOSTS`, empty by default) that stops DNS rebinding, cross-origin requests and cross-site WebSocket upgrades. It is not authentication — there is none — and it does not stop any local process. [`SECURITY.md`](SECURITY.md) is the reference for what that means.
