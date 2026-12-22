---
title: Architecture
status: active
created: 2026-01-01
updated: 2026-12-22
summary: Design rationale, key decisions, and domain layout for mike.
---

# Architecture

## 1. Overview

`mike` is a Rust reverse proxy that sits between Claude Code (or any other Anthropic-API client) and `api.anthropic.com`. It exists because two prior tools — `proxyclawd` (a forward MITM proxy with a TUI) and a mitmproxy-based weasel-detector — solved part of the problem but couldn't be operated together and couldn't scale past prototype. The proxy replaces both with a single design: capture every byte of Claude API traffic, store it in Postgres, surface it through a browser UI and an MCP bridge, and never break the client.

**mike captures and forwards**, with optional request and response mutation (§3–4). Feature defaults come from `FeatureToggles::default` in `crates/mike-base/src/feature_toggles/mod.rs`; `TOGGLE_META` declares whether changes are session-frozen, immediate, live-disable or restart-bound. Autonomous steering, model judges, dossier building, turn guard, directive proposals and the request-mutating feature toggles default off. Capture/maintenance helpers, harvesting, lesson refresh, semantic context and the operator-invoked prompt assistant default on. These are not a promise that all background activity is local: embeddings use their configured endpoint, and model-backed actions have additional settings and credentials. The semantic embedding path requires loopback unless `semantic.allow_remote_embedding` is enabled.

With no configured rewrites, queued reminders or recognized hook tokens, the forwarded request body is unchanged. Recognized hook resolver tokens are stripped even with `reminder_on_token` off; the toggle enables resolution, not stripping. Explicit mailbox messages can be delivered by the shared drain without the steerer toggle, while filter/lazy-section rules and compositions have their own gates. On the response side, `weasel_intercept` can withhold the first model answer and send a correction request whose upstream answer reaches the client (§4.5); The intercept stands aside on a request that carries `thread`. The `correction_thread` stage points a client's next thread continue at the message of an earlier correction follow-up.

Capture starts from the **original inbound request bytes** before mutations. Original and sent views are distinct, but stored traffic is not uniformly a raw-wire archive: compacted requests are reconstructed from normalized data and streamed responses from assembled content blocks (§10). In source containing #185, ordinary traffic without a usable canonical session id is forwarded without per-session mutations and recorded separately in `requests.sessionless_requests` when persistence is available (request body and metadata; response bytes subject to the response cap and stream completion). Alpha.5 forwarded that path uncaptured; `guards::evaluate_capture_admission` also sheds unmutated capture under memory pressure. Persistence failures or deliberately disabled persistence can leave no durable capture.

What's running at full deployment:

- **`mike` binary** — one Rust process that opens **three** TCP listeners (`crates/mike/src/serve/listeners.rs`).
  - `:9988` — proxy bind. Routes `/v1/{*rest}` and `/v2/{*rest}` to the proxy handler (`crates/mike/src/app.rs`). Claude Code points `ANTHROPIC_BASE_URL` here. Forwards to `api.anthropic.com` over HTTPS.
  - `:9989` — inspect bind. `/api/*` REST + `/api/ws` WebSocket. **There is no authentication on it.** A Host/Origin allow-list middleware (`crates/mike-base/src/web_base/host_guard.rs`) wraps the whole router and blocks DNS rebinding, cross-origin requests and cross-site WebSocket upgrades; it does not stop any local process, and it is not a login. See [`SECURITY.md`](SECURITY.md).
  - `:9990` — SPA bind. `spa_enabled` defaults to `true`. It serves the **whole `/api/*` router merged with the embedded SPA** (`spa_router` in `crates/mike/src/app.rs`), so the browser never has to cross ports.
  - Run with no subcommand on a TTY, `mike` starts its terminal UI instead of the server (`main.rs` → `bare_dispatch_target`); `mike serve` always serves.
- **`proxy-forward` binary** — the third workspace binary, on `:9987`. An HTTPS_PROXY MITM failover sidecar for traffic that can't go through the reverse-proxy path; auto-started by `scripts/start-proxy.sh` and runs alongside the other two for the lifetime of the stack. Ordinary `/v1/*` and `/v2/*` HTTP traffic can be routed through mike; WebSocket upgrades bypass capture and go directly upstream. A mike restart (a deploy stops mike, which drains for up to 10 s, then starts the new binary) does not send captured traffic past mike: a captured-path request that arrives while the routed leg has been down for less than 15 s (`CUTOVER_GRACE`, `crates/proxy-forward/src/health.rs`) waits for the next healthy probe (2 s apart by default) and is then routed, and a routed send that fails before sending marks the leg down, waits the same way and retries once. After 15 s the outage counts as real and requests bypass to Anthropic at once, so a crashed mike costs each request at most the first 15 s. Paths that are not the API (event logging, OAuth, the skills list) bypass by design. See [`crates/proxy-forward/`](../crates/proxy-forward/).
- **`vite dev` (SPA host)** — a **development** alternative for `:9990`, not the default. `scripts/start-proxy.sh` sets `MIKE_SPA_ENABLED=0` to hand the port to an independent Node process serving the SvelteKit SPA from source with HMR, proxying `/api/*` and `/api/ws` through to the inspect bind. Outside that script — a plain `mike` launch, and `scripts/deploy-proxy.sh` — `mike` serves the built SPA itself (`frontend/build/`, embedded via `rust-embed` — [`crates/mike/src/spa.rs`](../crates/mike/src/spa.rs)). The two are mutually exclusive on the same port (`MIKE_SPA_ENABLED` / `MIKE_SPA_BIND`).
- **`mike-mcp` binary** — separate Rust binary, spawned by Claude Code over stdio (`~/.claude.json`). Talks HTTP to the inspect bind and exposes the MCP tool catalogue: a lean `core` profile and additional named/full profiles, plus the resources in §6. Use `mike-mcp list-tools --core --json` or `mike-mcp list-tools --full --json` for the installed catalogue; source changes do not prove the installed binary is current.
- **Postgres** — single database holding every captured request, response, tool call, system prompt, operator turn, filter rule, and prompt composition. The source of truth for terminal traffic since the Phase 11 cutover (2026-05-03). pgvector is required for the embedding columns. The connection string is `MIKE_DATABASE_URL`; `scripts/capture-db/docker-compose.yml` defines a container that satisfies it. The database is split across domain schemas (`requests`, `sessions`, `memory`, `tools`, `agents`, `steering`, `launch` and more) — [`SCHEMA.md`](SCHEMA.md) is authoritative for which table lives where.

The proxy has no Anthropic-side credentials of its own — it forwards whatever the client sent. It has no global state beyond `AppState`, which is constructed once at startup and shared by reference across all three binds.

### Codex integration boundary

Codex protocol transport, Responses parsing and complete-body chunking live in the
independent `mike-codex` library. It has offline tests and no dependency on Mike,
SQLx, Axum or a running model. The host owns forwarding, durable staging, generic
document storage, session identity and reader routes. This adds no process or
separately released service.

Ordinary terminal launch selects Codex with `mike spawn open <folder> --runtime codex`
or `spawn_session(runtime: "codex")`, using the same selected terminal backend as
Claude. Herdr receives the requested agent kind. A launch-specific proxy URL binds the native
thread to the reserved Mike session; child threads remain distinct. Setup registers
MCP and removes Mike-owned hooks. Capture, identity and context injection use the proxy.

The MCP bridge resolves Codex's per-call thread metadata through
`GET /api/codex/session?thread_id=...`. This read-only route looks up the existing
runtime binding and returns the canonical Mike session only when the binding is
unique. Native child threads therefore use their own session even when the MCP
process inherited a parent's launch environment. Missing or ambiguous bindings
cannot authorize mail under the parent. The bridge supplies this caller to mail
and other session defaults; an explicit mail sender that contradicts it is refused.
Claude callers retain their process identity and captured-send fallback.

Herdr also uses this resolver to translate its native Codex thread identity for
listing, finding and closing a launched session. Opening returns the reserved Mike
ID; later lookups require the observed binding. Closing checks the current native
thread again, so a replacement thread in the same pane cannot be stopped using the
previous session's ID. Missing bindings leave the pane open.

`mike-codex::injection` validates and splices Responses input from seekable streams,
without rebuilding the original JSON or imposing a body cap. The host reuses Mike's
mailbox claim, redelivery, reminder admission and staleness policies. It appends
explicitly external Mike/peer context as a user message; it never promotes peer
content into system/developer instructions or changes native permissions. Non-turn
requests and unsupported bodies remain unchanged, with mail still pending.

Before forwarding changed input, the host persists complete original and sent
capture documents. Upstream success records `mailbox.capture_deliveries`, linking
the actual capture exchange and mailbox row by surrogate IDs. This delivery evidence
permits explicit acknowledgement but does not itself mark a message read. Durable
staging records accepted mail IDs so a restart can finish the receipt idempotently;
rejected input releases its undelivered claims. Reader receipts expose capture
references separately from evidence of reading.

A local Codex session with a verified native thread/home binding can receive a static
external notice through `codex queue --thread … --message …`. A running native TUI
picks it up while idle, with `--no-daemon` preserved and without `--resume`, hooks or
terminal typing. Managed launches must still be open. The next proxy request carries the mail. Queue success is only a
notification outcome; a failed notification leaves the message pending for the next
request, without claiming an automatic wake retry.

Complete request and response documents reuse known predecessor chunks through
ordered surrogate-ID references. Unchanged forwarded bodies share the original
request document. Injection creates a separate sent document, reusing the original
request chunks. Unknown content is
preserved independently of metadata projection. There are no new capture quotas or
automatic expiry policies. Existing retention guards protect sessions with captures.
Common reader views adapt Claude's existing requests without a second copy. See
[the runtime contract](RUNTIME_CONTRACT.md), [capture storage](CODEX_CAPTURE.md) and
[focused development checks](CODEX_DEVELOPMENT.md).

## 2. System Map

![Animated system map: one Claude Code turn moving through the proxy, Anthropic, Postgres, the inspect API, the web UI, mike-mcp and the optional proxy-forward sidecar](animations/system-map.svg)

```mermaid
flowchart LR
    CC[Claude Code] -->|/v1/* and /v2/*\nANTHROPIC_BASE_URL| Proxy["mike :9988\nproxy bind"]
    CC -.->|HTTPS_PROXY failover| Fwd["proxy-forward :9987\nMITM sidecar"]
    Fwd -->|HTTPS| Anthropic[api.anthropic.com]
    Proxy -->|HTTPS| Anthropic
    Anthropic -->|SSE stream\nor JSON| Proxy
    Proxy -.->|capture| State[(AppState\nin-process)]
    Proxy --> CC

    Browser[Browser] -->|HTTP + WS| Spa["mike :9990\nSPA bind\n(api router + embedded SPA)"]
    Vite["vite dev :9990\n(development only,\nMIKE_SPA_ENABLED=0)"] -.->|proxy /api/*| Inspect
    Spa --> State
    Inspect["mike :9989\ninspect bind"] --> State
    Inspect --> PG[(Postgres\ndomain schemas)]
    Spa --> PG

    MCP[Claude Code MCP client] -->|stdio JSON-RPC| ProxyMCP["mike-mcp\nbinary"]
    ProxyMCP -->|HTTP| Inspect

    Tui["mike TUI\n(same binary, no subcommand)"] --> PG

    State --> PG
    PG -.->|LISTEN/NOTIFY| Inspect
    Inspect -.->|WS broadcast| Browser
```

Three TCP listeners, one process, one shared `AppState`. The MCP bridge is a separate binary so it can crash, restart, or be replaced without touching the proxy's hot path. `proxy-forward` is a separate binary because it is a different interception model (CONNECT + per-domain TLS) that most operators never need. Postgres is the only persistent component — restart the proxy and all terminal traffic survives. During frontend development `vite dev` takes `:9990` from the SPA bind so a CSS edit doesn't require a `cargo build`; that swap is the only reason the SPA bind is optional at all.

## 3. Request Lifecycle

The path from `ANTHROPIC_BASE_URL=http://localhost:9988` to a streamed response in the browser is one async pipeline. `proxy/handler.rs` is now only the axum entry point — about forty lines that call four things in sequence:

```
engine::accept              → AcceptedRequest (parts, body, signals, session toggles, stored_body)
engine::run_request_pipeline → mutation stages + composer + capture + in-flight admission
engine::forward_to_upstream  → reqwest send
engine::finalize_and_respond → tee/buffer the response, snapshot, respond
```

The body-path work lives under `crates/mike-features/src/proxy/engine/` and `crates/mike-features/src/pipeline/`. The proxy router itself (`crates/mike/src/app.rs`, `proxy_router`) carries **no Tower layers at all** — it is two routes and `with_state`. The inspect and SPA routers are where the middleware is (§6).

`crates/mike-features/src/pipeline/mod.rs`'s `STAGE_ORDER` is the declared order of the mutating stages, and `proxy/engine/mutation_stages.rs` executes it in three phases, with the composer running afterwards from `proxy/engine/request_pipeline.rs` by way of `guards.rs`:

```
accept: extract parts + RequestSignals, resolve session toggles, keep the ORIGINAL bytes
        (no usable session id → proxy::sessionless: forward unchanged, store whole in
         requests.sessionless_requests; no mutation stages run)

run_mutation_stages — phase 1, pipeline::stages_before_steerer()
 1. filter                  (operator rule: drop/replace/append on text blocks)
 2. reminder_on_token       (strip/resolve the PUA resolver token from the last user message)
 3. lazy_sections           (strip a section, re-inject as <system-reminder> on trigger token)
 4. recall_injector         (<mem:recall> tag → lesson lookup → <system-reminder>)
 5. lessons                 (consolidated session-lesson injection)
 6. memory_keeper           (per-thread card for an open work thread)
 7. self_identity           (self-identity reminder)
 8. workspace_briefing      (roster and peer briefing: full once per session, then peers that joined or left)
 9. agent_lessons           (per-agent lesson injection)
10. reminders               (prior-request analyzer findings)
11. change_record_tail      (what other sessions changed since this one last looked)
12. code_findings           (mike-code: warnings and errors the session's own edit added, up to 3 per request, tool loops included)
13. git_read_hint           (fixed hint to read git history before editing)

run_mutation_stages — phase 2
14. steerer / mailbox drain (deliver queued nudges and cross-session mail on Primary turns)

run_mutation_stages — phase 3, pipeline::stages_after_steerer()
15. repeated_notices        (keep the first copy of each notice Claude Code adds to a delivered message, drop later copies)
16. read_dedup              (collapse repeated file-read results)
17. correction_thread      (continue a thread under the id of mike's last weasel-correction follow-up)

then, in request_pipeline.rs
18. composer                (byte-splice system[2] for the first composable request of a session)
19. capture-admission guard (shed → forward_without_capture, no row written)
20. request arrival         ← reserves the canonical RequestId from requests.requests_id_seq
                              (PersistHandle::reserve_request_id), admits the session; no request row yet
21. in_flight.register      (HTTP 503 + Retry-After if at capacity)
22. forward_to_upstream     (reqwest send)
23. tee SSE stream (streaming) OR buffer (non-streaming)
24. record_request          ← the one transaction that INSERTs the request row, final
25. NOTIFY proxy.row_changed → PgListener → WS broadcast
```

The per-session injection stages — `lessons`, `self_identity`, `workspace_briefing`, the diagnostic `reminders`, `change_record_tail`, `code_findings` and `git_read_hint` — run only on the session's own lane: `pipeline::is_session_own_lane` requires a primary-lane origin and no `x-claude-code-agent-id`, so a subagent, workflow agent or misfiled agent-id request never receives the parent's identity, lessons, briefing or findings. The gate only removes injections; each stage keeps its toggle.

The workspace roster lists at most 20 peers (`ROSTER_PEER_LIMIT`), most recently active first (newest captured request, else newest Remote Control heartbeat), and ends with a line counting the registrations it leaves out and pointing at `get_workspace_roster`. It leaves out ended peers, stale peers 30 minutes past their lease, and peers with no captured request whose heartbeat is 30 minutes old or more; an uncaptured peer with no heartbeat at all is judged by its lease alone (`crates/mike-launch/src/api/workspace/briefing/peers.rs`). After a session's first roster it gets only the peers that joined (full lines, filling free places up to 20) and the peers that left (by the label it saw them under); liveness, busy, and side-call rewrites of name, goal or next steps are not changes, and nothing is sent when membership is unchanged. The proxy stage and the client `/context` route share one per-session record of which peers each session was last sent (`RosterDeliveries`, in memory in `AppState`), so whichever path delivers first is the one the other diffs against. Both reconcile it with the held-block record (§4.9) first: when the session's thread root holds no roster block (a compaction cut it off, or the client never placed what `/context` handed it) the peer record is dropped and the full roster goes again; when the root holds a roster block but there is no peer record (a mike restart emptied it), the current peers are taken as delivered and only later changes are sent. A restart therefore does not send every live session its full roster again.

The stages use a mixture of session-frozen toggles, live settings, rule caches, DB lookups and the reminder queue. They are not uniformly a boolean-only fast path: rule stages inspect their configuration, mailbox delivery claims rows, and the steerer drain only delivers verdicts that background steerers already queued (no model call runs on the request path for steering). Requests marked `x-mike-client: prompt-assistant` are mutation-exempt and skip the stages and composition. See the gate table in [`REQUEST_FLOW.md`](REQUEST_FLOW.md).

Steps 20 and 24 are the two ends of the single-write request capture (covered below in §5): the row is INSERTed once, at step 24, and the request lives in the `RequestStore` until then. Step 23 is the SSE tee — a bounded `mpsc` channel splits the upstream byte stream into two consumers: the client-bound body channel (zero-copy `Bytes::clone`) and the parser task that produces `ProxyEvent`s. Backpressure on the parser channel propagates to the upstream read, which propagates to the client, which is the correct behavior — never drop events to keep the client fast. When `weasel_intercept` is armed (enabled *and* a non-empty forbidden-word list), `proxy/response/streaming.rs` replaces the plain tee with a buffered forwarder that can withhold the stream long enough to decide whether to replace it (§4.5).

Step 25 is the bridge between capture and inspection. `pg_notify` fires on row insert/update; a `PgListener` task spawned at startup converts every NOTIFY into a `ProxyEvent::RowChanged` and broadcasts it on the same `broadcast::Sender` that already carries SSE token deltas. Every WS subscriber sees both classes of events on one channel.

If the upstream returns a non-streaming response, step 23 collapses to a single buffered read and the snapshot runs immediately. If the client disconnects mid-stream, the body channel's send fails, the upstream read task exits, and the parser drains what it has before `close_aborted_request_in_db` (`store/persistence/request_lifecycle_close.rs`) writes the row once, with the `error` status and the message `stream aborted` — read back as `Error: stream aborted`. No `Pending` row is written during the request, so there is no boot-time sweep; on graceful shutdown `RequestStore::write_open_requests_at_shutdown` writes every still-open request as aborted ("proxy shut down during the request"). A hard crash between arrival and completion loses the requests that were in flight. `Pending` rows left by builds before this change stay as they are.

Identity across this pipeline is the ordinary case, not a guarantee: it is what happens when no stage fires, subject to the mailbox and hook-token exceptions in §1. Header masking and the per-pair `MAX_HEADERS` / `MAX_HEADER_BYTES` caps apply only to the **inspection projection** in `InterceptedRequest.request_headers` — inspection masking does not change forwarded credentials. `proxy/headers.rs` separately strips hop-by-hop headers and `Content-Length`, rewrites `Host`, and sets `Accept-Encoding: identity`. The body sent upstream is whatever the last firing stage produced. The composer's byte-splice preserves bytes outside the selected string and the placement of `cache_control` on `system[2]`, though changed text can change cache identity. The filter, lazy sections, reminder-on-token and read dedup use `wire::splice::splice_edit` to splice the changed leaves, members and array items. The reminder appender inserts a block into the last user message's content span. These paths record `<stage>_unspliceable` instead of rewriting when they cannot place the edit (see §4.1 and REQUEST_FLOW).

For the symbol-cited walkthrough of the proxy bind and the async capture pipeline see [`REQUEST_FLOW.md`](REQUEST_FLOW.md).

## 4. Request Modification Pipeline

![Animated pipeline: a request passes twelve of the eighteen stages and the composer; four armed stages add to the forwarded body while the captured stored_body stays the same](animations/mutation-stages.svg)

Seventeen stages plus the composer sit on the request path (the animation above predates some of them and shows twelve), and two can replace the response. They run in the fixed order declared by `pipeline::STAGE_ORDER`, listed in §3, each able to fail-closed without bringing the others down. Most can alter what Anthropic sees. The sections below describe the ones with non-obvious design rationale.

Most mutation features default off. The filter and `lazy_sections` instead depend on operator-authored rule rows; composition has its boot gate and per-class mode. The shared steerer/mailbox drain runs on Primary/PrimaryFirst requests and applies source-specific delivery checks. Explicitly authored mailbox messages do not require the autonomous steerer toggle.

Weasel intercept (§4.5) is the response-side stage: it scans the response, can withhold the model's stream and sends a follow-up upstream answer in its place.

### 4.1 Filter pipeline

Operator-authored rewrites of arbitrary text blocks in `system[]` and `messages[*].content[]`. Lives in [`crates/mike-features/src/filter/`](../crates/mike-features/src/filter/).

A rule has a matcher (`kind ∈ {text_substring, xml_tag}` against a block's `.text`) and an action (`action ∈ {drop, replace, append}`). First-match-wins per block. `drop` removes the block; `replace` overwrites `.text` in place (preserving `cache_control` and other sibling keys); `append` inserts a new text block immediately after the matched one. The bytes upstream sees are the post-filter bytes — there is no separate "pre-filter" path that runs alongside.

**A byte splice, not a reserialisation**: a `Rewrote` result writes only the changed texts and the dropped or added blocks into the client's bytes (`wire::splice::splice_edit`), so whitespace, escaping and key order survive everywhere else. The filter walker targets text blocks, not thinking/signature blocks. Fresh filtering is limited to `PrimaryFirst`; later eligible requests replay the captured system rewrite only when the system prompt matches (`filter/stage/mod.rs`). Blocks that differ from the captured ones only in `cache_control` still match: Claude Code's compaction request sends `{"type":"ephemeral"}` where the main thread sends `"ttl":"1h"`, and the prompt cache does not key on it, so the rewrite is sent with the request's own `cache_control` values (`filter/replay/cache_control.rs`).

Rules are **DB-only state**: every rule lives in `rules.rules` (Postgres). On startup, `AppState::new` loads the table, sorts by `(sort_order asc, id asc)`, and stores the ruleset into the in-memory `ArcSwap` the proxy hot path reads. There is no config-file projection — the old file-based bootstrap is not part of the runtime path, and the proxy never writes it. A single-writer mutex (`write_lock` in `filter/service`) serialises the read-modify-write of the `ArcSwap` across concurrent API mutations. CRUD is exposed via `GET/POST/PATCH/DELETE /api/filter/rules` on the inspect bind; create/patch return `{rule, warnings}` (the `warnings` array is always `[]` today, retained as a stable wire shape), and delete returns 204.

**Scope is a project id.** A rule applies to a request when its `project_id` equals the request's `project_id` from the request signals (`filter::project_scope_matches`). A rule with no `project_id` is global and applies to every request. A rule written through the API names its project by any selector `mike project show` accepts; the service stores the project's id, and shows the project's display key. Rules that older binaries wrote with a path naming no project were retired to `projects.retired_scoped_rows`, which `mike project show --unresolved` lists. Every insert, delete or change on `rules.rules` bumps the `filter_rules` row of `memory.change_generations`, and the service rebuilds its rule set when that generation moves, so a rule written by another process or machine takes effect without a restart (`filter/service/follow.rs`).

The filter's failure posture is fail-closed: bad JSON or no match returns `FilterOutcome::Unchanged`, and an edit the byte splice cannot place returns `FilterOutcome::Unspliceable` (recorded as `filter_unspliceable`); either way the original bytes flow upstream untouched. Zero-alloc fast paths fire for empty rule list and all-disabled-rules.

### 4.2 Lazy prompt sections

Two trigger-conditional injection kinds sharing one once-per-context-window injector. Lives in [`crates/mike-features/src/lazy_sections/`](../crates/mike-features/src/lazy_sections/). Runs against the post-`reminder_on_token` body, after the filter pipeline (§4.1) and before the recall injector (§4.3).

Like the filter, `lazy_sections` has **no feature toggle** — it is gated only by whether an operator-authored rule row of the relevant `FilterKind` matches. With no such rows it never fires.

- **`FilterKind::LazySection`** — strips a heading-delimited system-prompt section, replaces it with an operator-authored stub, and re-injects the full section as a `<system-reminder>` block only when the rule's trigger token appears in the MOST RECENT assistant turn.
- **`FilterKind::InjectReminder`** — injects an operator-authored reminder body when the trigger token appears in the MOST RECENT assistant turn, with no section strip (pure injection). `value` is the operator label (not a match target), `text` is the injected body, `trigger_token` is the marker.

Every request re-strips the configured sections from that request's own current system block — re-extraction, not storage; nothing is cached server-side between requests. Fail-safe: any parse/shape failure returns `Unchanged` and the post-filter bytes forward untouched. Rewrites contribute to the transformation manifest and sent-view patches, with firing rule ids folded into the shared `firing_rule_ids` list. `filtered_request_body` is retained for legacy rows.

### 4.3 Recall injector

Same-turn recall injector. Lives in [`crates/mike-lessons/src/recall_injector/`](../crates/mike-lessons/src/recall_injector/). Runs after `lazy_sections` (§4.2), against the post-lazy-sections body.

When the agent emits `<mem:recall topic="X"/>` in assistant text, the proxy detects the tag on the *following* request (when the assistant text is replayed in conversation history), queries `memory.lessons` for matching topic rows in the session's project, and appends a `<system-reminder>` block to the next user message. The one-turn latency is structural and intentional.

Gated by the `recall_injector` feature toggle (session-scoped, **default `false`**, settable via `/settings`). The fast path (no `<mem:recall>` tags present, or the feature disabled) is a synchronous scan only — zero DB calls; a hit while enabled takes `project_id` from the request signals and performs one lookup per distinct topic, capped at `max_lessons_per_topic` (default 5) lessons per tag.

A topic that matched no lesson is mapped to a known topic by a side call, or recorded as unmapped. These answers live in `memory.recall_topics`, keyed by `(project_id, topic)`: a mapped answer is kept 24 hours, an unmapped one 1 hour, and at most 2,000 are held (`recall_injector/recall_topics/`). The request path reads them from memory only; new answers are queued and written in the background. Every write bumps the `recall_topics` row of `memory.change_generations`, and each process reloads the live rows when it moves, so one machine's answers reach the others.

A session learns the tag grammar from the topic catalog that the session-start lesson reminder carries when `recall_injector` is on and at least one selected lesson is withheld from the reminder's content because a topic skill that carries it is installed in its project (the withheld set is `list_topic_lessons_withheld_from_content`, refreshed with the lesson snapshot; a topic lesson with no installed skill is delivered in full like any other lesson) (`format_topic_catalog` in [`crates/mike-lessons/src/recall_injector/formatter.rs`](../crates/mike-lessons/src/recall_injector/formatter.rs)). The catalog names `<mem:recall topic="X"/>` and `<mem:update topic="X" kind="...">the rule</mem:update>`; a test feeds the catalog's own `<mem:update>` example through the harvester so the taught form and the parsed form cannot drift apart. The weekly learning audit counts both tags per project ([`docs/LEARNING_OPERATIONS.md`](LEARNING_OPERATIONS.md)).

### 4.4 Prompt composition

System-authored, class-keyed rewrites of `system[2].text` (the agent identity prompt — typically a 10–80 KB body shared across thousands of requests). Lives in [`crates/mike-features/src/compose_prompt/`](../crates/mike-features/src/compose_prompt/).

Every request gets a `prompt_sha256 = sha256_hex(system[2].text)` computed after the volatile-line registry strips operator-authored regex patterns (e.g. the billing header carrying `cc_version=...`) — these strips affect only the classifier hash, never the bytes sent upstream. Matching compositions are looked up in an `Arc<ArcSwap<HashMap<String, Composition>>>` cache.

Composition mode is per-class:

- **`observe`** (default) — stamp `prompt_sha256` on the request observation row, do not rewrite bytes.
- **`template`** — byte-splice the composition's text into `system[2]` of the **first non-title-sidecar request of each session**. Subsequent requests in the same session take the passthrough path so Anthropic's prompt cache stays hot.
- **`replace`** — full all-three-blocks rewrite. Gated for V2; rejected at the API layer with 400.

The skip-haiku gate (`is_first_composable_request_in_session`) is how the cache stays hot. Title-sidecar requests (haiku model + the title-gen markers Claude Code emits) are always passthrough and do not consume the session's "first composable" slot — the opus main-agent request that follows is the composable target.

The byte-splice rewrite is the cache-preserving primitive. `compose_template` finds the original `system[2].text` value's JSON-encoded form inside the raw body bytes and substitutes it with the composition's text encoded the same way. Every byte outside that one string-value range — field order, whitespace, unicode normalisation, the `cache_control: {type: ephemeral, ttl: 1h}` annotation on block 2 — survives untouched. Failure modes (signature mismatch, parse error, splice miss) return `Passthrough` and the original bytes flow upstream.

The `prompt_sha256` stamp is attempted beyond composable requests, subject to recognizable system shape and `TurnOrigin::stamps_capture_identity`. Composable (`PrimaryFirst`, non-probe) requests get it as a side-effect of `classify_and_compose`; other eligible origins get it via capture-only `ComposerService::observe_prompt_identity()` (`compose_prompt/mod.rs`), which runs the identical `parse_system_blocks → strip_volatile_lines → prompt_sha256_from_block_text` pipeline before the compose match and never touches the upstream bytes. Before Phase 14 the stamp was `PrimaryFirst`-only, so ~99% of requests stored no system prompt.

The full composition schema (`system_prompts`, `prompt_compositions`, `request_system_prompts`, `prompt_composition_revisions`, `volatile_line_patterns`) is documented in [`SCHEMA.md`](SCHEMA.md). The inspect API surface (`/api/prompts/compositions`, `/api/prompts/anomalies`, `/api/volatile-lines`) declares its MCP coverage in [`crates/mike/src/api/manifest.rs`](../crates/mike/src/api/manifest.rs).

### 4.5 Weasel intercept

A buffer-then-decide SSE intercept that can suppress an upstream response entirely and replace it with a correction request. Lives in [`crates/mike-features/src/weasel_intercept/`](../crates/mike-features/src/weasel_intercept/).

The `weasel_intercept` toggle **defaults off**, and even when on it arms only if `forbidden_words` is non-empty (`proxy/response/streaming.rs`: `weasel_armed = session_toggles.weasel_intercept && !forbidden_words.is_empty()`). With an empty word list the request takes the normal zero-latency streaming path. The intercept also stands aside for a request whose body carries a `thread` field (Claude Code 2.1.278+; `server_holds_the_answer`, `reason_code` `weasel_thread_request`), because the server keeps the original answer as thread history and a replacement would diverge from it.

Scanning covers streamed (`text/event-stream`) responses only. When the intercept is armed and the upstream answers with a buffered body, no scan runs, so a forbidden word in that answer is never seen. That case is recorded rather than silent: the request gets a `not_scanned_buffered` row in `requests.response_intercepts`, and every weasel correction writes a `weasel_correction` row there too. Rows are keyed by session and only optionally by request, so they survive an original request that never persisted. The `requests.intercepted` flag alone is not evidence that an intercept ran: it is written by an UPDATE that matches no row when the original request has none.

When armed, the normal SSE tee (§3 step 23) is replaced by a **gated forwarder** (`weasel_intercept::run_gated_forwarder`). It splits the upstream bytes into SSE frames and passes each frame to the client as it arrives. Nothing is held except the newest text: the last `longest phrase − 1` characters of text stay back until newer text shows they cannot be the start of a listed phrase. Thinking, tool calls and every other frame pass at once.

- **No phrase appears** — the client receives the upstream bytes unchanged, a few characters of text behind.
- **A listed phrase completes** — the gate cuts the reply just before it. The scanner returns the byte offset where the phrase starts in the reply's text, and the text before it is the cut's `kept`. The frames that carry any part of the phrase were still held, so none of it reached the client; the held frames are never forwarded. Instead the gate builds one `text_delta` frame for the open block carrying the held text that falls before the phrase (`stitch::text_delta_frame`), and the forwarder sends it, then closes the block, so the client has exactly `kept`. It mints a new `RequestId`, builds a `CorrectionRequest` body from the original request + an assistant turn holding `kept` (trailing whitespace trimmed, since the API rejects an assistant turn that ends in it; left out when nothing is left) + the operator's correction prompt, which by default asks the model to continue from where it was cut without that phrase, and sends it upstream. The continuation is stitched onto the same message: its `message_start` is dropped and its content blocks are renumbered to follow the blocks the client already has. When `kept` ended in whitespace, the continuation's leading whitespace is dropped (`stitch::Stitcher`), because the client already has it. The reader sees one reply: the text up to the phrase, then the model carrying on without it. `weasel_after` still gets the full text, phrase included.

The rest of the first upstream answer is still read to its end for capture, in the background, while the correction is already streaming.

Both the original and the correction request are persisted. The original is marked `intercepted=true` with `correction_request_id` populated — a bigint FK to `requests(id)` ON DELETE SET NULL; the correction is reserved a request id before its upstream connect and written once, at its own completion.

### 4.6 Steerer fleet

An evaluation fleet that reacts to response/diagnostic completion, turn-close and quiescence events and can produce a structured session nudge. Lives in [`crates/mike-features/src/steerer/`](../crates/mike-features/src/steerer/). Every evaluation runs in a background task. The request-time drain (`steerer/stage/mod.rs`) only delivers verdicts already queued, so a turn-end steerer's verdict reaches the next prompt without a second judgement on the forwarding path. There is no same-request turn-close judge: it selected steerers with the trigger point `turn_closed`, which the schema has never allowed, so it never judged anything (removed in 3fa903451, together with the 1.5 s wait the drain had for it). The acceptance-criteria writer runs only for a session enrolled in an enabled verifier, the only steerer that reads criteria (`criteria_have_a_reader`, `steerer/fleet/ask_ledger.rs`); the in-memory steerer registry is checked first, so with no verifier enabled no query and no model call runs.

The fleet is managed as a background task. Each member steerer follows the same two-stage pattern:

1. **Cheap gate** — a pure, synchronous predicate. If the gate misses, no LLM call is made.
2. **LLM verdict** — an OpenRouter `response_format: json_schema` structured-output call using the fleet's configured model (`openai/gpt-5.6-luna` default). The verdict is a typed struct; a `confidence` field must clear the steerer's `confidence_threshold` (per-row `params`, default 0.7) before the candidate fire is trusted, and a 2-of-3 quorum of independent verdict samples must then agree (temet-ai/mike-private#116). Deterministic overrides and `force_fire` bypass both. Verdict calls retry up to 3 attempts on transient failures (empty content, schema parse errors, transport errors, timeouts); HTTP 4xx responses are definitive and are not retried. The retry logic lives in `crates/mike-base/src/llm/openrouter/` and is shared by the Verifier and the LLM judge.

When a steerer fires, its intervention and delivery state are recorded, and the delivery path can push through an available Remote Control channel or queue a `SystemReminder` for request-time fallback. Mailbox messages prefer an active MCP channel listener before the Remote Control path; other reminder sources have their own delivery policies. The Primary/PrimaryFirst drain claims pending reminders, checks mailbox/staleness/dedup policies, and appends admitted content using `reminders::inject::inject_system_reminder`. A pushed reminder may reach an idle session without waiting for a human follow-up; an acknowledgement prevents duplicate fallback. Per-steerer debounce and one-fire-per-turn gates suppress repeat interventions.

**The whole fleet is off by default.** The `steerer` feature toggle defaults `false`, and every sub-config `enabled` in `steerer/config.rs` (`steerer`, `refocus`, `correction`, `judge`) defaults `false` as well. This is not an oversight to be corrected: the fleet reads a session's traffic, sends a digest of it to a third-party model, and then writes into the session's next prompt. Both halves — content leaving the machine, and proxy-authored text entering a conversation — are why it stays opt-in. Even with the toggles on, a missing `MIKE_STEERER_OPENROUTER_API_KEY` makes verdict calls fail fast and skip; background failures do not abort forwarding; an eligible same-request judge is still awaited up to its configured timeout.

**RefocusSteerer** (`refocus.rs`) — the original fleet member. Re-grounds a drifting session toward the thread worklog anchor. Requires session enrolment; `debounce_turns = 3` default.

**Filter rule replay** — the runtime filter engine rewrites afresh only on a session's first main-lane request (`PrimaryFirst`); every later request in that session replays the stored rewrite (`FilterStage::apply_replay`), and the replay is skipped when the request's `system[]` is not the captured one (`crates/mike-features/src/filter/stage/mod.rs`). A subagent request never takes the fresh path and never matches a main session's replay, so a rule anchored on text only a subagent's `system[]` carries does not rewrite subagent traffic. The rules are rows in `rules.rules`, hot-swappable via the filter CRUD API, but a change reaches only sessions whose first request comes after it, because a running session keeps replaying the rewrite it captured.

**VerifierSteerer** (`steerer/verifier/`, evaluation in `steerer/fleet/steerer_eval/`) — detects an assistant claiming completion without backing evidence. It evaluates a turn only when the session has an active `steering.enrolments` row for it, and only on main-lane turns (`primary` and `primary_first`): subagent, sidecar and probe turns are skipped in `steerer/fleet/triggers/`. The verifier row carries `auto_enrol = true`, so a session is enrolled when its first request creates it; a session that started before the row existed, or a row with `auto_enrol = false`, is never evaluated.

Evaluation applies the following gates. A declined nudge need not create an intervention; evaluation/abstention state is separately observable, so an absent intervention alone does not mean the turn was never considered:

- **Invocation gate:** the steerer row's `invocation`. `every_turn` passes. `pattern` passes when a line of the row's newline-separated `pattern` column matches the response text or the tool-call summary; `invocation_gate_passed` and `pattern_matches` in `steerer_eval/gates.rs` define the matching, and the operator-edited `pattern` column decides which completion claims are ever judged.
- **Limit per session:** before anything else, and before any judge call, the notes this session received recently from any steerer. The rule is `steerer/note_policy.rs`, the one place that decides whether a note may be sent, and it reads the notes with `session_notes_since`, which counts a note that was delivered, pushed or is still waiting to be, and leaves out one that was withdrawn or never sent. At `steerer.session_note_limit` notes inside `steerer.session_note_window_minutes` (3 in 60 by default) the steerer is not judged at all. A steerer whose last note to this session was labelled wrong is also not judged, for `steerer.wrong_note_mute_hours` (24 by default). The turn guard asks the same rule (see Turn guard below), and `mike verifier-replay` applies it as of the replayed moment.
- **Debounce and one fire per turn:** a per-session, per-steerer `DebounceLedger` (`debounce_turns`), then a check that the steerer has not already fired for this operator turn.
- **Arming:** `derive_arming_state` (`steerer/arming.rs`). A turn is armed when a `corrected` outcome sits within the last `arming_window_turns` closed turns. A session's first `suppress_first_n_turns` closed turns are suppressed unless the text carries an explicit done-claim marker (`has_explicit_done_claim`).
- **Judge call and gates:** an OpenRouter verdict, then one deterministic override (an unread inbound mailbox message forces a fire, because the judge cannot see the mailbox; a non-zero Bash exit does not, because the judge already reads every call's outcome in the trajectory digest), the `confidence_threshold`, the need grade, and the 2-of-3 quorum.
- **Need grade:** every verdict carries `need` (low, medium or high; the rubric is `NEED_RUBRIC` in `steerer/verdict.rs` and travels in the schema every judge call sends). A session with no note in the window gets a note at medium or high; once it has had one, only high passes. The order of checks on a verdict (fires, confidence, need) is `stop_before_quorum` in `steerer/note_policy.rs`, which the live path and the replay both call. A verdict stored before the grade existed reads as high.
- **What every judge is also shown:** four sections of the session's dossier, rendered by the dossier's own steerer renderer and appended to the judge's message (`steerer/fleet/session_block.rs`): the notes this session already received in the window with how it took each one (`notes`), what opened the turn (`opening`: the operator, or a background task, mail, a steering note, Claude Code's compaction request), how the earlier turns ended, from the last turn the operator opened up to this one (`turns`: who opened each and the last 600 characters it wrote, so an ask an earlier turn delivered is not judged as open), and the operator's last three reactions with their replies word for word (`reactions`). The block is cut to 8,000 characters by the dossier's allocator and loads only what those sections read (`Needs::for_sections`).
- **What counts as the operator's ask:** text the operator did not write (Claude Code's compaction request, a task notification, mail) is not written to the session's ask ledger and is left out wherever the ledger is read for a model (`written_by_the_operator` in `steerer/verifier/ask_ledger.rs`). A message the operator sent mid-turn is reduced to the operator's words (`operator_words` in `dossier/genuine/words.rs`): Claude Code's lead-in and closing sentence are dropped before the text is stored as an ask, and wherever a steerer's judge is shown the operator's messages, replies or corrections.
- **Verdict input:** the originating user ask (`last_user_message`), a compact summary of the turn's tool calls (name + Bash `command` or Read/Write/Edit `file_path`, capped at 30 calls / 4 000 chars), and the assistant response text sourced from `DiagnosticReady` (race-free). The setting `steerer.verifier.input_budget` (default `verifier-input-v1`) caps every section of the verifier's user message: the response text is cut from the front (the tail is kept), the accumulated ask keeps the first and the newest entries, and the session action list becomes a counted projection of the newest calls; every cut says what it left out. The pattern gate, arming and the deterministic overrides still read the uncapped inputs, and `uncapped` restores the whole message.
- **Evidence cross-check:** the judge is instructed to verify claims against what actually executed. "Tests pass" with no Bash test-runner command in the tool calls is flagged unbacked. "Removed X / 0 matches" with no rg/ast-grep command is flagged unbacked. A Write/Edit to the relevant file is considered backing evidence for "file updated".
- **On confident verifier:** injects a nudge built from the `SteererVerdict` (`steerer/verdict.rs`: `fires`, `confidence`, `reason`, `nudge`, `need` and the per-criterion `checklist` with its evidence).
- **Fire persistence:** each successful nudge is persisted best-effort as a `steering.interventions` row via `insert_intervention` (`store/persistence/steering/intervention.rs`). The fires table went through two renames — `steering.false_done_fires` → `steering.interventions` (`20260629000002`), and the steerer itself `false_done` → `verifier` (`20260826000001`, which also replaced `steering.false_done_rate_v` with `steering.verifier_rate_v`). The rate view joins interventions to `memory.operator_turns` via a set-based range join (`start_request_id <= trigger_request_id <= end_request_id`) to compute, per project, the fraction of nudged turns whose outcome was subsequently classified `corrected`, excluding judge-failed fires. Rate data is exposed at `GET /api/steering/verifier-rate` and the `get_verifier_rate` MCP tool.
- **Config:** `steerer.verifier` — `enabled = false`, `confidence_threshold = 0.7`, `debounce_turns = 2`, optional `model` override.
- **Advisory notes wait for the end of a turn:** a note from an efficiency-class steerer is marked advisory on its reminder. The drain holds it while the request is part of a tool loop and delivers it with the session's next turn, and the operator's next message does not make it stale (`stage/reminder_dispatch/staleness.rs`).
- **Labels:** the reply labeller (`steerer/reply_label/`) grades each delivered note once the turn that carried it has ended, or ten minutes after delivery, and reads everything the session wrote from the note to the end of that turn. A label written by an older labeller version inside the last 72 hours is graded again and replaced.

**Judged outcomes** — see the current turn-judge/projection design in §8 and the turn lifecycle in §15. Terminal capture emits `OperatorTurnClosed` after a successful snapshot (`store/terminal_snapshot.rs`). Outcome projection combines eligible live verdicts and operator labels through the single projection writer.

### 4.7 Client-served stages (temet-ai/mike-private#442)

A client such as tether can take a stage over for one session: it reads from a mike route what the stage would add, delivers it inside Claude Code, and from then on the proxy stands aside for that session and records why in the request manifest. Each stage has its own `client_serves_*` feature toggle (global, applies immediately, settable from `/settings`). While a stage's toggle is off its route takes nothing over: `/context` leaves that block out and the single-purpose routes answer `409 Conflict`, and the proxy keeps the stage. `client_serves_self_identity` defaults on, because tether#1 measured step 1 reading 99.7% of its prompt from cache with tether placing the text against 43.6% with mike splicing it; every other stage defaults off and is moved one at a time.

`/context` also takes `earlier`: the user-side texts the session's history already carries, which tether sends with the first prompt of a resumed or forked session (the engine's `$.session.messages({ as: "api" })`, read before that session's first request reaches the proxy). Each `<system-reminder source=…>` block in them counts as held for the session (`held_blocks::note_sent`) until its first request rebuilds the record, so a fork is not handed the protocol and briefing its history holds; it still gets its own `self_identity` and `workspace_identity`, which name the new session id.

| Stage (`pipeline::STAGE_ORDER`) | Route tether takes it from | Toggle | Manifest outcome when mike stands aside | Stays in the proxy because |
|---|---|---|---|---|
| `filter` (`text_substring`, `xml_tag`) | none: tether reads them but cannot apply them in Claude Code | none | none | they rewrite text inside Claude Code's own prompt, which no hook can: [`decisions/prompt-shaping-wire-only.md`](decisions/prompt-shaping-wire-only.md) |
| `reminder_on_token` | none | none | none | it matches tool results inside the request, which no hook sees before the model does |
| `lazy_sections` | `GET /api/sessions/{id}/prompt-shaping?project=`: tether turns each `inject_reminder` rule with `append` and a text into a standing section | `client_serves_prompt_shaping` | those reminder rules are left out of the stage for that session; lazy-section rules still run | stripping a section out of Claude Code's prompt only works on the wire |
| `recall_injector` | `POST /api/sessions/{id}/recall` `{project, topics}` | `client_serves_recall` | `recall_served_by_client` | |
| `lessons` | `POST /api/lessons/for-prompt` (per lesson, with revisions; every asking session is served by its client) | `mod_lesson_delivery` | `session_lessons_held_by_client` (this one stage writes its manifest rows as `session_lessons`) | The `lessons` client stage, declared by the route and by `lessons` in `/context`'s `serves`. The stage also records `session_lessons_already_present` with `lesson_ids`: lessons the session holds at their revision in `memory.lesson_holdings` (given by the route, injected by the proxy while the thread root still holds the block that carried them, or seen tagged in a request; no lesson is offered again on a request count) and lessons routed `standing` or `covered` in `memory.lesson_routes` are left out, the rest are still injected (`reminders/session_lessons_stage.rs`, `lesson_delivery/select.rs`, `lesson_delivery/holdings.rs`) |
| `self_identity` | `POST /api/sessions/{id}/context` `{project}`, block `self_identity`: one line naming the session id, left out once the proxy has added it (until a compaction) | `client_serves_self_identity` (on) | `self_identity_client_take_pending` while tether holds a late answer carrying the block (checked first); `self_identity_served_by_client` once the client declared it (at session start, or the first `/context` call even when its answer reached tether too late); `self_identity_already_in_conversation` when the conversation carries the id line; `self_identity_record_unknown` on a continuation the held-blocks record does not know | |
| `workspace_briefing` | `/context`, block `workspace_briefing` (the full roster once, then only joined and left peers; absent when nothing changed) | `client_serves_workspace_briefing` | `workspace_briefing_client_take_pending` (checked first); `workspace_briefing_served_by_client`; `workspace_briefing_already_delivered` for a session whose client does not serve it | |
| `agent_lessons` | `POST /api/sessions/{id}/agent-context` `{agent_type}` (agents resolve by `agents.name` too) | `client_serves_agent_lessons` | `served_by_client`, for that agent type only | |
| `reminders` (analyzer findings) | `/context`, block `reminders`, with `findings_ready` | `client_serves_reminders` | `reminders_served_by_client` | |
| `change_record_tail` | `/context`, block `change_record_tail` (one cursor: each read advances it) | `client_serves_change_record_tail` | `change_record_tail_served_by_client` | |
| `git_read_hint` | `/context` with `serves: ["git_read_hint"]`, block `git_read_hint` (the hint's text; tether gives it after a main-loop Bash git read) | `client_serves_git_read_hint` | `git_read_hint_served_by_client` | |
| `steerer` (drain: mailbox and launch briefs) | `POST /api/sessions/{id}/mail/claim` | `client_serves_mail` | `mailbox_served_by_client` | steerer notes still drain: they are mike's own |
| `repeated_notices`, `read_dedup` | none | none | none | they rewrite the request's history, which only the wire carries |
| `mike_session_roster` (tool; no stage) | `GET /api/sessions/{id}/proxy-tools`, calls through `POST /api/sessions/{id}/proxy-tools/{name}` | none | none: tether registers the tool at session start and serves it from the session's first request. mike declares and answers no tool of its own, so a session's `tools` never change under a thread (a changed tools array fails a thread continuation with `thread_fingerprint_mismatch` and makes the API drop every earlier thinking block, `input_transformations` reason `prefix_binding_mismatch`) | |
| compositions (`compose_prompt`, before the pipeline) | none: tether applies none | none | none | they replace Claude Code's own system blocks, which only the wire carries |
| `weasel_intercept` (response side) | `POST /api/sessions/{id}/weasel-guard` | `client_serves_weasel_guard` | `weasel_served_by_client`, at request time | |

Every route answers 400 for a session id that is not a UUID. Which stages a session's client serves is one record, `client_stages` (`crates/mike-base/src/client_stages.rs`), written to `sessions.client_stages` and reloaded at startup for the last 7 days, so a restart does not send the proxy's copies again. A client declares its stages three ways: tether's workspace heartbeat and registration carry `serves` when the session starts (`POST /api/workspace/heartbeat`, `POST /api/workspace/register`); `/context` declares `self_identity`, `workspace_briefing`, `change_record_tail`, `reminders` and the names in its `serves` before it gathers anything, so a slow answer cannot leave the proxy unaware; and each single-purpose route declares its own stage. A stage is declared only while its `client_serves_*` toggle is on, and the proxy reads the toggle again on every request. A session that never declares a stage is unchanged. `client_stages::STAGES` is the one stage list: it holds `lessons` (toggle `mod_lesson_delivery`, also declared by `/api/lessons/for-prompt`) and `mail` (toggle `client_serves_mail`, declared by `/mail/claim`; the steerer drain, Remote Control push and fleet wake read it). A name mike does not know is logged once per process as `client stage unknown` and answered back as `unknown_stages` by `/context`, `/api/workspace/register` and `/api/workspace/heartbeat`. `agent_lessons` keeps its own record.

**Client takes (temet-ai/mike#631).** A `/context` answer that reaches tether after the prompt it was for went out is a *late answer*: tether keeps it for the next prompt. Each `/context` block carries `keys` (`[{source, sha256}]`, the held-blocks key of each `<system-reminder>` it holds) so tether can report exactly what it keeps. tether reports on `POST /api/sessions/{id}/client-report`: `take_kept {take_id, keys}` when it keeps an answer, `take_cut {take_id, keys}` for blocks it left out because mike already holds them, and `take_dropped {take_id, reason}` (`superseded`, `held`, `expired`). mike keeps each take as a `client_take` memo (`crates/mike-base/src/client_takes.rs`, a `MemoView` on `state.session_memos`, expiring 6 h 11 min after `kept_at`; settled and dropped rows stay until then so a count can read them). While a take is pending, `self_identity`, `workspace_briefing` and `memory_keeper` stand aside for its sources with `*_client_take_pending`. tether does not report placing it: the held stage (`pipeline::held::observe`) settles a pending take when the client's own bytes carry its keys, in the tail or the history (`placed`), or, when none of its keys is there but a client tail block of the same source is, by source (`placed_by_source`, logged `client take key mismatch`). Cut and seen keys combine in either order; a compaction leaves a take pending. Takes are boot-complete memos, so a mike restart loads them before the listener binds.

**What tether reads and writes (temet-ai/mike#631).** `GET /api/sessions/{id}/client-state` answers `{project: {uuid, id, root_path} | null, context: {id, began_at, cause} | null, holds: [{source, sha256}] | null}`. `project` is the session's recorded project, merges followed (`coalesce(merged_into_id, id)`), with the root of its location; tether reads it instead of matching paths against `/api/projects`. `holds` is the held-blocks epoch of the session's current context (loaded from `requests.injected_blocks` within 300 ms when not in memory); it is `null` when mike does not know it, and between a compaction or clear tether reported and the next forwarded request (`held_blocks::note_context_reset`), so tether places a late answer whole. `/context` also takes the session's recorded root over the body's `project` for the briefing it renders, so a container folder in the body (temet-ai/mike#575) no longer decides it. `client-report` also takes `started {source: startup|resume|fork|clear, continues?, permission_mode?}`, `permission_mode {mode}` and `compacted` / `cleared`: each admits a session mike has not seen through the #630 path (`SightedVia::ClientReport`); a resume, fork or clear fills `parent_session_id` and `parent_via` when empty, a permission mode fills `sessions.permission_mode` when empty, and a compaction or clear calls `record_context_start` with tether's event id. The answer lists `accepted` and `failed` event ids; tether resends the failed ones. Each block is rendered by its stage's own builder, so the text the client delivers is the text mike would have added, and a fleet template seat gets no blocks.

### 4.8 Earlier turns

Since Claude Code 2.1.278 a request may carry `thread: {type: create|continue, previous_message_id}`, and a continue body holds only the messages new since that response. mike does not rebuild the earlier turns; each stage reads what it needs from a source it already has (temet-ai/mike#618):

- **The reply the request continues.** `StageBody::continued_reply()` is the assistant message named by the body's `thread.previous_message_id`, found in memory through `RequestStore::continued_reply` (`crates/mike-base/src/conversation/reply.rs`) in the reply map `HeldReplies` (`conversation/replies.rs`: up to 4,096 replies or 64 MiB, keyed by upstream message id, fed by `remember_reply` in `proxy/response/streaming.rs` and `remember_reply_body` in `store/request_completion.rs`). There is no chain walk and no database read; after a restart it is missing for the first request of each thread. `ContinuedReply::latest_assistant` takes the body's last assistant message when the body has one, else that reply. recall reads `<recall>` tags only there (a tag in an older reply is not found again), lazy sections look for their trigger token there, git read hint looks for a git read there, read dedup pairs the tool results with its Read calls, and the R1 thinking guard of recall and lazy sections looks for a thinking block in the body or that reply.
- **The operator's recent prompts.** The lesson query and memory keeper's context take the request's own user prompts first, then the session's captured prompts: `human_prompt` on its earlier main-lane requests in the request store (`RequestStore::main_lane_prompts`, `store/session_prompts.rs`; turn origin `primary`/`primary_first`, no agent id, not a tool loop, a retry of the same step counted once). Agent lessons use the request body alone: they are decided on a subagent's first request, which carries the whole subagent conversation.
- **Lesson tags.** `tagged_in_body` reads `[lesson:N rev:M]` tags in the request's own messages only; `memory.lesson_holdings` is durable, so a tag seen on an earlier request is already held.
- **Whether a mike block is already in context** (self identity, memory keeper's card): the held-blocks record of temet-ai/mike#612 through `held_blocks::in_context` (`crates/mike-base/src/held_blocks/in_context.rs`). It answers from the record when the record knows the session, from the body when the body carries the block's marker, and otherwise `Unknown` on a continuation: self identity then records `self_identity_record_unknown` and memory keeper `memory_keeper_record_unknown` and both stand aside, so a session whose record could not be loaded is never given a block twice. The workspace briefing asks the record a narrower question, `held_blocks::holds_source(session, BRIEFING_SOURCE)` (`reminders/workspace_briefing.rs`): `Some(true)` when the root holds a roster block or one was handed out and not yet seen, `Some(false)` when the record knows the session and its root holds none, `None` when the record does not know the session. With `None` it scans the body for the briefing or identity block, and hands the answer to `RosterDeliveries`, which drops its peer record on `Some(false)` and sends the full roster again.
- **The text-origin classifier** (`capture_register.rs` live, `mike decisions replay`) takes the previous prompt, how often the prompt was sent before and whether a `ScheduleWakeup` or `CronCreate` call scheduled it from the body and, on a continuation, from the session's captured prompts, the continued reply and its captured tool calls (`llm/text_origin/captured.rs`; the replay reads the same from `requests.requests`, `tools.uses` and `PersistHandle::predecessor_reply`, `decisions_replay/text_origin_captured.rs`).

### 4.9 Repeated blocks (temet-ai/mike#613)

After the stages run, `pipeline/held.rs` reads the forwarded body of every request on the session's own lane and records each `<system-reminder source="...">` block in it (`crates/mike-base/src/held_blocks/`). It reads the raw form and the form Claude Code escapes hook output into (`&lt;system-reminder source="...">`), so tether's blocks count as well as the proxy's. A block is keyed on its source and the SHA-256 of its trimmed inner text. A block that is in the client's original bytes is carried by the client; one only in the forwarded bytes, by the proxy.

What a session holds is kept per thread root: the latest request with `thread.type` `create`, or with no `thread` field. That is the session's first request, or the first request after a compaction, which carries the summary and the messages Claude Code kept. A create request's earlier messages seed the set (carrier `context`), and its last user turn is what this request delivers. A continue request adds its blocks to the root it continues. A block that arrives while the session already holds the same source and content under the same root is a repeat. The request's manifest gets a `held_blocks` row with reason `injection_repeat` and the repeats in its parameters.

A create request that does not open with the compaction summary is a re-create: Claude Code sends the whole conversation again after the server thread expired. The API binds each thinking block to the exact prefix it was produced under, so every block the session held must come back at the same place, or the thinking after it is dropped. A block the previous root held that the re-create does not carry is recorded as a replay miss (carrier `missed`, manifest reason `injection_replay_missed`).

The stages run before the request row exists, so the record first names the request by the proxy's in-flight counter (`RequestRef::InFlight`). `pipeline::held::observe` hands a `Pending` through the pipeline to `capture_register`; right after `mint_capture_id`, `Pending::bind` renames the request in the record to its `requests.requests.id` (`RequestRef::Captured`) and writes its blocks to `requests.injected_blocks` from a spawned task, with every request id a captured one (temet-ai/mike#642). The manifest is written with the request row, so its `root_request_id` or `repeat_of_request_id` is `null` where it names this request itself. A request that never reaches capture (a guard answers it) drops its `Pending`, which takes the blocks it delivered back out of the record, and forgets the root if the request started it. Before the first stage runs, `pipeline::held::begin` reads a session's latest root back from that table when it is not in memory (a restart), within 300 ms, and then begins the request in the record from its incoming body (after the injected-block replay): a create request, or one with no `thread` field, becomes the root the stages see, with what it carries; a continue request's blocks count as held for its stages. The `/context` route loads the same way inside its budget (`PersistHandle::load_held_blocks`). A continue request that still arrives before its root is in memory loads it in the background and is recorded then. The Wright check `injection_repeats` (cadence `regular`) groups the last 24 hours of repeats and replay misses by source and carrier.

The record is what decides whether a block goes again (temet-ai/mike#612). A block handed out but not yet seen in a request (appended by a stage, pushed out of band, or returned by `/context`) is noted as sent (`held_blocks::note_sent`) and counts as held until the next request on the session's lane arrives; if that request does not carry it, it may go again. Readers:

- Every proxy stage that adds a block goes through one delivery point, `injection::append` (or `reminders::inject::inject_system_reminder`, which wraps it): it asks the record before it appends and notes what it appended as sent. The diagnostic reminders, lessons, self identity, workspace briefing, change-record tail, code findings, git read hint, recall, the steerer and mailbox drain and the memory keeper (reminder source `MemoryKeeper`) all use it; a scan test (`injection/delivery_point_tests.rs`) fails when a production file appends a block any other way (temet-ai/mike#614).
- The injection gate (`crates/mike-features/src/injection/`) suppresses a `OncePerSessionPerContent` reminder (lessons, recall, diagnostics, workspace briefing) and the self-identity reminder with reason `already_held` when every block in it is held; it keeps no delivered map of its own. Its wake-interval map for steerers stays.
- `/context` (`reminders/client_context.rs`) leaves out every block the root holds and notes the rest as sent. The workspace identity block carries only what the session should be told again when it changes within one root: its name, role, instructions, and a goal set with `set_session_goal`, a launch or a registration (`sessions.session_goals.goal_source` other than `side-call`). A goal and next steps written by mike's side calls go in a second identity block that is sent only beside the first, so a side-call rewrite does not send the identity again (temet-ai/mike#616). The proxy's full briefing still carries both.
- The self-identity and memory-keeper stages stand aside when the root holds a block of their source; with no record they fall back to scanning the body. The workspace briefing does not stand aside: it reads `holds_source` and lets `RosterDeliveries` decide between the full roster, the joined and left peers, or nothing (§4).
- The git read hint goes once per root; the memory note (`recall_injector::formatter::memory_note_for`) names each relevant topic in a block of its own and explains the memory tags in another, and leaves out the ones the root holds. The per-session `explained` set these used is gone.

## 5. Data Model

Postgres is the source of truth for terminal traffic. The in-memory `RequestStore` is a live-capture staging pool — it holds in-flight stream state until snapshot, then the entry is removed.

Tables fall into four families. See [`SCHEMA.md`](SCHEMA.md) for the full reference (columns, indexes, constraints, migration history).

The database has since been split into domain schemas — `requests.requests`, `sessions.sessions`, `tools.uses`, `tools.results`, `agents.dispatches`, `memory.operator_turns`, `rules.rules`, `overrides.overrides`, `system_prompts.system_prompts`, and so on. The bare names below are the family names, not the qualified identifiers; take the qualified names from `SCHEMA.md` or the migrations, never from this section.

**Core traffic.** `requests.requests` is the request parent table with a database-generated bigint identity. The row is INSERTed once, at completion or abort, with every column final (`record_request`); the request is held in the `RequestStore` until then, and the same transaction inserts `responses.responses` when response metadata exists. Streamed content is coalesced into `responses.stream_blocks` (text, thinking and tool-use blocks), not one row per SSE delta. `requests.messages` and `requests.tools` link canonical messages/tool definitions, `requests.deltas` supports per-turn retrieval, and envelope/sent patches support compacted original and forwarded views. See §10 for reconstruction and fidelity limits.

**Tool plane.** Normalised in the 2026-05-05 cutover; FK shape finalised in the 2026-06-04 squash. `tool_uses` has `id bigint GENERATED ALWAYS AS IDENTITY` as its PK; the wire-format `tool_id` (`toulu_...`) is retained as a UNIQUE natural key. `tool_results` holds one row per tool result block; **`tool_use_id REFERENCES tool_uses(id)`** (bigint FK, ON DELETE CASCADE) is the matcher — restart-stable, enforced by Postgres, no in-memory state. `agent_dispatches` is the typed extension table for `Agent` tool calls (FK to `agents(id)`). `request_tools` holds tools **declared** in `body.tools[]` (distinct from `tool_uses`, which is invocations). Per-tool JSONB-path indexes on `(input->>'file_path')` for Read/Write/Edit and a trigram GIN on `(input->>'command')` for Bash drive the file-touch and command-search queries.

**Operator turns.** One row per Claude Code user prompt, spanning everything the model did between that prompt and the next operator input. Two-state lifecycle: `OPEN` (`closed_at IS NULL`) → `CLOSED` (`closed_at IS NOT NULL`). At-most-one-OPEN-per-session is *not* DB-enforced — the `operator_turns_one_open_per_session` partial unique index was dropped intentionally in the 2026-06-04 migration squash (data-backed: concurrent same-session traffic overwhelmingly *extends* the open turn rather than opening a second one, so the invariant held with 0 violations). Re-add it only if a future feature introduces 3+ concurrent primary `user_prompt` requests per session. Aggregates are read-side: `operator_turn_aggregates_v` (tool counts, tokens, files touched, agents dispatched) and `operator_turn_text_v` (user_prompt + final_assistant_text reconstructed from `responses.stream_blocks` via `STRING_AGG`) — never denormalised columns. `operator_turn_chunks` holds the embedded chunks (`vector(768)`, the configured `embedding.model`, `embeddinggemma` by default) for semantic recall via pgvector HNSW.

**Prompt composition.** `system_prompts` has `id bigint` PK with `prompt_sha256 TEXT UNIQUE` as the content-address — the 30 kB main-agent blob stored once. `prompt_compositions` has `id bigint` PK with `uuid UNIQUE` and `prompt_sha256 UNIQUE`; it FK-references `system_prompts(id)` via `system_prompt_id bigint`. `request_system_prompts` is the 1:1 per-request observation. `prompt_composition_revisions` is the history table (every PATCH writes a snapshot row in the same transaction). `volatile_line_patterns` is the operator-authored regex registry applied before classification.

**Sessions, projects, agents, lessons, messages.** `sessions` has `id bigint` PK with `session_uuid UUID UNIQUE` as the external key; all children carry `session_id bigint FK → sessions(id)` — the string is only joined back at query time, and the API contract (string-keyed REST/MCP responses) is preserved. `projects` is the cascade root. `agents` is the named agent registry (`id bigint` PK, `uuid UNIQUE`, source ∈ `observed/file_backed/dynamic`); `agent_instances` tracks one row per `(agent_id, dispatch_id)` pair. `lessons` is project-scoped agent memory consumed by `recall_project_context`. `messages` + `request_messages` + `request_deltas` is the canonical message dedup subsystem: one row per unique canonical-JSON message keyed by SHA-256, eliminating the N² redundancy of repeating the conversation tail in every request body.

**Launch domain.** `launch.launches` is one row per launch attempt by mike's own terminal launcher, whatever the outcome — `id bigint` PK, the full claude argv and full brief text (never a slice), and a `result` of `pending`/`success`/`unconfirmed`/`failed`. `launch.templates` holds the warm templates `mike spawn fork` starts from, one live row per name (a re-warm supersedes rather than overwrites, so historical forks keep a resolvable `template_id`). `launch.runs` groups launches sharing a `--run <id>` into one backend workspace/tab. `launch.backend_validations` is the history of every live terminal-backend validation, whoever triggered it. See §18 and [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md).

The ER diagram and full column listing are in [`SCHEMA.md`](SCHEMA.md).

## 6. Inspection Surface

The inspect bind (`:9989`) is the operator's entire interface to captured traffic; the SPA bind (`:9990`) serves the identical `/api/*` router merged with the embedded SPA, so anything said here about `:9989` is equally true of `:9990`. Three transport layers share the same `AppState`.

**There is no authentication on either bind.** The only gate is `crates/mike-base/src/web_base/host_guard.rs`, a Host/Origin allow-list middleware applied to the whole router alongside the CORS layer. It rejects a request whose `Host` is not a bind address or a configured host, and a request or WebSocket upgrade whose `Origin` is not in the CORS allow-list — which stops DNS rebinding and cross-site requests from a browser, and stops nothing at all from a local process. Configure extra hosts with `inspect_allowed_hosts` / `MIKE_INSPECT_ALLOWED_HOSTS` (default empty) and extra origins with `spa_origins` / `MIKE_SPA_ORIGINS` (default `http://127.0.0.1:9990` + `http://localhost:9990`). [`SECURITY.md`](SECURITY.md) is the reference for the trust boundary; it is not repeated here.

**REST.** Every route is declared in [`crates/mike/src/api/manifest.rs`](../crates/mike/src/api/manifest.rs) as the single source of truth. Each route declares a `Coverage::Tool(...)`, `Coverage::Resource(...)`, `Coverage::AggregatedInto(...)`, or `Coverage::Exempt { reason }`. MCP tools are demand-driven, not parity-driven (decision 2026-06-12, issue temet-ai/mike-private#133): `Exempt` is the default for new routes, and a tool is added only when a real agent workflow needs one. `crates/mike-mcp/tests/manifest_coverage.rs` enforces integrity only — every declared tool/resource must exist, and every MCP tool must be backed by a manifest entry (no orphan tools). Adding a route requires a manifest entry (usually `Exempt { reason }`); it does not require an MCP tool. Inspect traffic reads use the helpers in `store/persistence/rehydrate/`; raw versus reconstructed body provenance is exposed by body APIs (§10). Writes are CRUD on `/api/filter/rules`, `/api/prompts/compositions`, `/api/volatile-lines`, `/api/agents`, plus pin/TTL mutations on `/api/sessions/{id}/pin` and `/api/projects/{path}/pin`.

The router's layer stack is assembled in `crates/mike/src/api/manifest.rs`, outermost first: `CorsLayer` (origin allow-list) → `CompressionLayer` → `PropagateRequestIdLayer` → `TraceLayer` → `TimeoutLayer` → `SetRequestIdLayer` → the `host_guard` middleware. None of it wraps the proxy bind, which is the point of splitting the routers (§8, "Decision: Separate Routers for the Proxy and the Inspection Plane").

**Who calls the inspect API.** A `route_layer` (`crates/mike/src/api/route_counter.rs`) counts every inspect request in `inspect_requests_total`, exported by `GET /api/metrics`, with the matched route pattern, the method and the product token of the caller's `User-Agent` (first 40 characters, `unknown` without one); because it labels by the matched pattern, its cardinality is bounded by the route table, and Wright can read the same counter. The inspect router is served with the peer address, and the counter logs at info the first request per route, method and peer port in each hour (the seen set is bounded at 4,096 keys), so `ss -tnp 'sport = :9989'` maps a logged port to a pid. Every HTTP client mike builds names itself: reqwest clients come from `mike_base::http_client` and send `mike/<version> <component>`, `mike-mcp` sends `mike-mcp/<version>` and proxy-forward's health prober `proxy-forward/<version> health`; proxy-forward's upstream client still forwards Claude Code's own headers unchanged. So `client="unknown"` in the counter is code outside this repository.

**WebSocket.** `/api/ws` upgrades to a broadcast subscriber. Two classes of frames:

- **Per-request payload frames** (`TextDelta`, `ThinkingDelta`, `ToolUseStart`, `ToolInputDelta`, `ToolUseEnd`, `ResponseComplete`, `ResponseError`, `UsageReceived`, `DiagnosticReady`, `StreamingStarted`, `ModelConfirmed`) — emitted by the SSE parser as the upstream stream unfolds. Drive mid-stream rendering in the SPA's request-detail view.
- **`RowChanged` frames** — emitted by the `PgListener` task in response to `pg_notify('proxy.row_changed', ...)` triggers. Carry `{table, id, session_id, op}`. The authoritative refetch trigger for list stores in the SPA. The covered tables are the variants of `RowChangedTable` (`store/models/proxy_event.rs`), each backed by a `*_row_changed` trigger in the migrations — requests, sessions, filter rules, prompt compositions, interventions, mailbox messages and threads, lesson injections, steering evaluations, consolidation actions and runs, session-judge verdicts, LLM calls, session embeddings, launches, launch fleets, and the tables only workers read: `lessons` (`memory.lessons` and `memory.lesson_shape_findings`), `rejudge_runs`, `guard_thresholds`, `wright_reply_jobs`, `runtime_threads`, `workspace_questions`, `wright_repairs`, `wright_followups`, `steerers`, `dossier_directives`, `semantic_anchors`, `correction_qualifications`, `session_embedding_sources`, `change_generations` (`memory.change_generations`), `wright_check_runs`, `wright_problems`, `locations` (`projects.locations`, and a project's merge target or uuid), `checkout_edits` (an edit tool call in `tools.uses`), and `workspace_session_registrations`, `remote_control_channels` and `runtime_session_facts`, which the project roster reads, and `eval_rollups`, which the cross-session worker reads (migrations `20261124180200`, `20261120166400`, `20261120166600`, `20261120166900`, `20261120166992`, `20261120167100`, `20261120167200`, `20261120167210`, `20261120167500`, `20261120167510`, `20261120167900`, `20261123140000`, `20261123120000`; [`SCHEMA.md`](SCHEMA.md#notify-triggers-power-the-ws-live-feed--channel-proxyrow_changed)). Add a trigger and a variant together; neither alone does anything. The worker-only tables have no SPA reader; a worker waits on each through the change feed (§9, "Workers Wait on the Change Feed").

`MemoryShed` and `MemoryTick` frames push the live system panel without polling. `Lagged` is a synthetic frame the broadcast layer emits when a subscriber falls behind — carries `skipped: number` so the SPA can render a reconnect banner.

**MCP bridge.** [`crates/mike-mcp/`](../crates/mike-mcp/) is a separate binary using `rmcp 3.1` over stdio. It talks HTTP to the inspect bind — no shared in-process state, no Cargo dependency on the proxy crate. Tools are registered in [`crates/mike-mcp/src/tools.rs`](../crates/mike-mcp/src/tools.rs); run `mike-mcp list-tools` for the authoritative list and count. The bridge serves a lean **`core`** profile by default; additional named profiles and `--full` / `MIKE_MCP_PROFILE=full` expose other catalogues. Deferred tools remain callable by name. Derive membership from `mike-mcp list-tools`, rather than copying a fixed count or list into this document. The bridge is **not read-only**: alongside the read tools (`list_requests`, `get_request`, `get_request_body`, `get_session`, `list_session_tool_uses`, `diagnostic_stats`, `recall_project_context`, etc.) it exposes mutating tools — full `*_filter_rule` and `*_prompt_composition` CRUD, `record_lesson` and `delete_lesson`. Session/project pin+TTL lifecycle is SPA/operator-only via the REST API — no MCP tool wraps it (removed after zero usage ever, [issue #226](https://github.com/temet-ai/mike-private/issues/226)). Alongside the tools, `crates/mike-mcp/src/resources.rs` publishes three listed resources — `proxy://status`, `proxy://requests`, `proxy://sessions` — as synthetic JSON indices, and reads two further URI prefixes that are not listed but resolve: `proxy://requests/{id}` and `proxy://sessions/{id}` for a single row. All tracing goes to stderr — stdout is reserved for the JSON-RPC wire so a stray log line cannot corrupt the protocol. Every tool also accepts an optional `select` argument — RFC 6901 JSON pointers with `*` wildcard support — that projects the result down to just the requested parts; it's stripped before per-tool argument parsing and applied to the result envelope after the tool returns, so it never reaches tool-specific validation. See [`crates/mike-mcp/src/tools/select.rs`](../crates/mike-mcp/src/tools/select.rs).

The SPA is the consumer of REST + WS. It is a SvelteKit app served by `mike`'s own SPA bind on `:9990`, or by `vite dev` on the same port during frontend development (see §1). The full route map, component inventory, store catalogue, WS event taxonomy, and TypeScript type list are in [`ROUTES.md`](frontend/ROUTES.md).

For per-turn request rendering, the SPA reads `GET /api/sessions/{session_id}/requests/{request_id}/deltas` (full canonical message JSON per added/removed row, session-scoped so a cross-session request id 404s instead of leaking) and resolves the predecessor via `predecessor_request_id` on the request projections — targeted retrieval against the `request_deltas`/`messages` dedup store rather than fetching two whole request bodies per band and diffing in-browser. This is a retrieval optimization, not display truncation (bodies still render in full); the inline `request_body` remains the source of truth and the empty-deltas fallback. Phase 14.

## 7. Configuration

Configuration loads in a 4-layer figment pipeline. Earlier layers provide defaults; later layers win on conflict.

```
defaults  <  per-user config file  <  MIKE_* env  <  CLI flags
```

Precedence is named and documented by the library, not by manual `if-let` chains.

**The config file is a figment layer; `.env` is not read.** `config::load` resolves the installation's paths (`config::paths::InstallationPaths`: `$XDG_CONFIG_HOME/mike/config.toml`, else `~/.config/mike/config.toml`, or the file `--config <path>` selects), reads that TOML as the layer above the defaults, rejects keys that are not boot settings, then merges the `MIKE_*` environment and the CLI flags. The binary does not search for or load a `.env`; an existing one is imported explicitly with `mike import-dotenv`, and the repository's development scripts export their checkout's environment themselves. The file is written atomically with mode 0600, and its format and key mapping are in [`CONFIGURATION.md`](CONFIGURATION.md). `mike print-config` renders the boot config as TOML *output* followed by a labelled `LIVE OVERLAY` section read from `config.settings` and `config.feature_toggles` and a `SETTINGS IN FORCE` section (each machine's loaded settings version; `--machine` picks whose keys to list), and `--shell` renders the boot config only, as shell exports for launcher scripts; neither is a file loader.

So there are exactly three things to know about configuring mike:

- **Boot-time shape** — `MIKE_*` environment variables (or the per-user config file) and CLI flags, over the defaults in `crates/mike-base/src/config/proxy_config_defaults.rs`. These cover the things that cannot change while the process runs: bind addresses (`MIKE_LISTEN_ADDR`, `MIKE_INSPECT_ADDR`, `MIKE_SPA_BIND`, `MIKE_SPA_ENABLED`), the upstream URL, the timeout matrix, body caps, `MIKE_DATABASE_URL`, and the two security allow-lists `MIKE_SPA_ORIGINS` and `MIKE_INSPECT_ALLOWED_HOSTS` (§6).
- **Secrets** — `MIKE_STEERER_OPENROUTER_API_KEY` for every OpenRouter caller (steerer fleet and the judges). Env only; never persisted through `/settings`, which reports only whether it is present.
- **Everything else** — `/settings`, backed by Postgres. That is the runtime source of truth, described below.

`persist_enabled` defaults to `true` and needs `MIKE_DATABASE_URL`. When the URL is missing or unreachable, `AppState::new` fails fast — there is no silent fallback to in-memory mode. `persist_enabled = false` selects that mode deliberately.

> **Filter rules are not configuration.** They live only in the `rules.rules` table and the in-memory `filter_config` ArcSwap, authored at runtime via the inspect API / MCP `*_filter_rule` tools. There has never been a `[filter]` block to look for.

### Live settings subsystem

`MIKE_*` env vars are the boot-time defaults. Once the proxy is running, the operator's canonical surface is `http://localhost:9990/settings` — one page, two disjoint sections:

**Master feature toggles** (`GET /api/settings/features`, `PATCH /api/settings/features/{key}`) — the feature enables declared by `FeatureToggles` in `crates/mike-base/src/feature_toggles/mod.rs`. They map to `config.feature_toggles` and the in-memory ArcSwap; `TOGGLE_META` carries scope and reactivity. Use the endpoint or source registry for current membership and defaults.

**Settings catalogue** (`GET /api/settings`, `PATCH /api/settings/{key}`) — the tunable, non-boolean parameters, validated at runtime against the compile-time `SETTINGS_META` registry. The registry is assembled in `crates/mike-base/src/settings/meta.rs` from per-area files — `meta_global.rs`, `meta_pipeline.rs`, `meta_session_scoped.rs`, `meta_workers.rs`, `meta_operations.rs`, `meta_launch.rs` — which are the catalogue's source of truth; read the count from them or from the endpoint, never from a number written here. Values are persisted in the open-keyspace `config.settings` Postgres table. The GET response shape is `{ settings: SettingMeta[], steerer_openrouter_configured_via_env: bool }` — the OpenRouter API key value is never exposed, only its presence.

Reactivity is encoded in each entry's `scope` and `applies` fields:

- **`scope: "session"` / `applies: "new_sessions"`** — resolved once at a new session's first request and frozen for that session's lifetime. A flip via `/settings` affects only sessions that start afterward on that machine; in-flight sessions keep their snapshot, and since temet-ai/mike#629 a restart of mike keeps it too, for 30 days after the session's first request. Toggles and settings live on `AppState` as one versioned `InForce` snapshot; `resolve_session_toggles` freezes both from it once per session and records the freeze in `state.session_toggle_freezes` ([Mike state](#decision-mike-state-records-what-each-running-mike-has-loaded-runs-and-depends-on)).
- **`scope: "global"` / `applies: "on_restart"`** — folded onto `ProxyConfig` at `AppState::new` (via `apply_settings_overrides`). A flip persisted in the DB takes effect on the next process restart; until then the key is listed in `restart_pending` (the boot row, `/api/health`'s `state.settings`, `mike print-config`, `mike doctor`).
- **`applies: "immediate"` or `"live_disable"`** — consumers consult the live toggle/setting. A live-disable worker can be stopped immediately, but re-enabling may need a restart if its task was never spawned. Read the particular entry and worker gate rather than assuming all settings have the same lifecycle.

The two surfaces are intentionally disjoint: `/api/settings/features/{key}` for the master enables; `/api/settings/{key}` for fine-grained parameters. Setting `steerer` to `false` via the features endpoint suppresses the steerer fleet; tuning `steerer.confidence_threshold` goes through the catalogue endpoint.

## 8. Architecture Decisions

The sections below preserve the historical "why" for every major architectural choice — the rationale that survives even when the implementation evolves. New work should respect these decisions or change them explicitly.

### Decision: Reverse Proxy (not Forward/MITM)

**Choice**: Client sets `ANTHROPIC_BASE_URL=http://localhost:9988`, proxy forwards to `api.anthropic.com` over HTTPS.

**Why not forward proxy (MITM)**:

- Requires generating a CA certificate and trusting it system-wide or via NODE_EXTRA_CA_CERTS
- Requires CONNECT tunnel handling with dynamic TLS cert generation per-domain
- More code, more failure modes, more user setup
- The old proxyclawd's entire proxy.rs (500+ lines) was dedicated to this complexity

**Why reverse proxy works**:

- Client sends plain HTTP to localhost — no TLS between client and proxy
- Proxy connects to upstream over HTTPS using reqwest (standard TLS, webpki roots)
- Full read/modify access to request and response bodies
- Simpler setup: one env var (`ANTHROPIC_BASE_URL`)
- Same inspection and modification power with less code

**Tradeoff**: Only intercepts traffic explicitly pointed at it (not all HTTPS). This is fine — we only care about Claude API traffic.

### Decision: Channel-Based SSE Tee

**Problem**: Proxy must forward SSE events to the client in real-time AND parse them for inspection/storage. The old mitmproxy setup solved this by disabling streaming entirely (buffer-streams.py) — unacceptable UX.

**Pattern**:

```
Upstream SSE stream (Bytes chunks)
        |
   Poll loop task
        |
        +---> mpsc::Sender --> SSE parser task (extracts events, stores in state)
        |
        +---> Response body channel --> Client receives SSE in real-time
```

- Bounded mpsc channel (32–64 items) for the parser
- If the parser is slow, backpressure propagates to the upstream read, which slows the client stream — correct behavior
- Parser task uses `eventsource-stream` for robust SSE parsing (handles split UTF-8, multi-line data)
- Client disconnect detected via sender close — triggers upstream request cancellation
- `Bytes::clone()` is O(1) (Arc refcount bump); no data copy on the tee

### Decision: Bounded State with Eviction

**Problem**: Old proxyclawd stored requests in `Vec<InterceptedRequest>` with no limit. Under sustained traffic, memory grew unboundedly.

**Design**:

- `HashMap<RequestId, InterceptedRequest>` for O(1) lookup
- `VecDeque<RequestId>` for ordering (newest first)
- Maximum capacity (default 1000 requests) — caps the live-capture staging pool
- `tokio::sync::RwLock` (not Mutex) — reads don't block each other
- WebSocket snapshot + broadcast for real-time UI updates

**Phase 11 cutover (2026-05-03)** changed the role of the in-memory store. Postgres + the BYTEA body columns became the source of truth for terminal traffic. Every inspect-API read endpoint now queries the DB directly via `store/persistence/rehydrate/` (`fetch_request_by_id`, `fetch_session_request_summaries_paginated`, `list_diagnostic_findings`, etc.). In-flight stream state lives in the bounded `InFlightRegistry` (a `DashMap` keyed by `RequestId`) until snapshot, then is removed. The `RequestStore` struct stays — it is still exercised by the live capture path (handler insert, SSE updater, terminal snapshot staging) — but boot-time rehydrate was deleted outright (it was a multi-gigabyte RAM bomb on populated databases).

Eviction now runs **DB-side** via the per-session TTL sweep in `crates/mike/src/retention_worker.rs` (the old `sweep.rs` is gone), with pin/TTL cascade through the `effective_ttl_for_session` helper. The in-memory pruner is retained but is no longer the retention authority.

### Decision: State Survives Restarts

temet-ai/mike#632. A restart of mike, of tether or of a machine forgets no state fact: a link that was
open stays open, a hold keeps running, and a block a session already holds is not sent again.

**Problem**: about thirty per-session records, the LLM link breakers, outage tracker, usage-limit
gate, provider backoff and the call limiter lived only in process memory, and several emptied
themselves whole at a size limit. omit's proxy restarted 11 times in 31 hours on 4 Dec 2026, and each
restart forgot all of them. Nothing recorded when or why mike restarted.

**Design** (`crates/mike-base/src/state_store/`):

- **The `state` schema** — `state.boots`, `state.llm_links` (per machine and link),
  `state.llm_limiter_windows`, `state.session_memos` (per session, kind and subkey) and
  `state.worker_memos` ([`SCHEMA.md`](SCHEMA.md#domain-state)).
- **The handle** — `StateStore<K, V>` is a cache over one source that can load one key, fill rows at
  boot and save through the writer; a read-only source (#634's session view) has no writer. A store
  filled whole at boot reads a miss as absent; any other store reads it as `Read::Unknown` until
  `get_or_load` (workers, 2,000 ms) answers. Eviction is per entry, least recently used; no store
  clears itself whole. `SessionMemos` is the one cache of `state.session_memos`, keyed by session;
  each per-session store is a typed `MemoView<T>` on it, decoded once. A session is *primed* once
  its rows are loaded; until then its memos read `Unknown`, never a false absent. Eviction drops a
  whole session with its primed mark and its held lessons, so the next request primes it again.
  `client_take` rows (#631's) are loaded whole at boot and kept outside session eviction until they
  are settled or expire. Memos past `expires_at` leave memory; at most 256 decoded filter replays stay
  in memory, and a session pushed out of that cap is primed again from its row.
- **The writer** — a put changes the cache and marks the key dirty; it never waits on the database.
  One `StateWriter` per process (`writer/`) saves dirty keys every 250 ms, or at once at 500, latest
  value wins, each batch sorted by primary key so row locks are taken in one order. Transient errors
  (SQLSTATE classes 08, 40, 53, 57) retry from 1 s doubling to 60 s and are given up after 30
  minutes. A refused batch (any other error, classes 22 and 23 above all) is written again in halves
  down to single rows, so one bad row costs only itself. At shutdown it flushes for up to 5 s and
  writes `stopped_at` and `unsaved_at_stop` to its boot row. Every give-up is logged at error level
  and counted in `/api/health`'s `unrecorded_state_writes`. A smoke run starts no writer.
- **The boot load and boot row** (`crates/mike/src/serve/state_boot.rs`, before the workers and the
  bind; [`STARTUP_FLOW.md`](STARTUP_FLOW.md)) — reads this machine's links and limiter windows, the
  memos and held lessons of sessions active in 24 h (marked primed), every unexpired `client_take`,
  the worker memos and the held blocks of sessions seen in 24 h, under a 5 s deadline; then records
  the boot in `state.boots`.
- **Machine join and heartbeat** — before the startup sequence `serve` joins this machine, and after
  the boot row is written it beats every 60 s; see "Decision: Machine State Decides Where Work
  Runs" below.
- **The prime** — `run_mutation_stages`, tether's `/context` and `/api/lessons/for-prompt` prime a
  session not primed yet with one statement capped at 50 ms; the stages then read memos synchronously.
  What each stage does on `Unknown` is in [`REQUEST_FLOW.md`](REQUEST_FLOW.md).
- **Caches of a table** keep their table and lose their whole clear: `client_stages::DECLARED`
  (`sessions.client_stages`, evicting entries not declared for 7 days), `seat_fact::FACTS`, the held
  lessons in `SessionHoldings` (`memory.lesson_holdings`) and `held_blocks` `EPOCHS`
  (`requests.injected_blocks`). Model-answer memos (prod point, guard, proposer, proposal guesses,
  eval prelabels, merge suggestions) read the recorded answer from `decisions.records` before they
  call a model.
- **The inventory** — `crates/mike/tests/state_store_inventory.rs` with `state_stores.toml` lists every
  static store and every listed field store with one kind (`handle`, `cache_of`, `in_flight`, `local`,
  `display_only`, `derived`) and fails on an unlisted store or a whole clear on a handle, cache or
  in-flight store.

### Decision: Normalised Tool Data Plane + Operator-Turn Lifecycle (cutover 2026-05-05)

**Problem**: The tool surface lived as JSONB blobs on `requests` (`tool_calls`, `tool_results`) plus three compatibility views and a per-process in-memory `tool_use_id → request_id` matcher in `store/mod.rs`. Operator turns carried 13 denormalised aggregate columns maintained by a periodic `recompute_for_session` recompute job. Three compounding failure modes:

1. **The matcher only worked while the proxy was running.** A restart between a tool-use being captured and its tool-result arriving silently dropped the linkage — no FK to enforce it on disk.
2. **Aggregates drifted from source.** The recompute job rewrote columns from JSONB on a session-keyed schedule; a missed tick or partial settle left `tool_call_count` and `tools_used` stale.
3. **JSONB-as-storage hid relationships.** "Show me every Bash invocation across the last 24 hours" required `jsonb_array_elements` over every `requests.tool_calls` blob.

**Cutover** (migration `20260505000001_normalised_tool_data_plane.sql`, against a stopped proxy; FK shape subsequently finalised in the 2026-06-04 migration squash):

- **`tool_uses`** (`id bigint` PK; `tool_id TEXT UNIQUE` natural key) — one row per tool call, `input` JSONB carrying the wire payload verbatim. Per-tool JSONB-path indexes; new tools require no schema migration.
- **`tool_results`** — one row per `tool_result` block. **`tool_use_id REFERENCES tool_uses(id)`** (bigint FK) replaces the in-memory matcher.
- **`agent_dispatches`** — typed FK from a tool_use row to `agents(id)` for `Agent` calls.
- **`operator_turns`** thinned to two states (OPEN / CLOSED) with one-time transition. The cutover added an `operator_turns_one_open_per_session` partial unique index; the 2026-06-04 squash dropped it again, so at-most-one-OPEN-per-session is a convention the write path maintains, not an enforced constraint (see §5).
- **Read-side aggregate views** — `operator_turn_aggregates_v`, `operator_turn_text_v`, `file_touches_v`. Aggregates are SQL, not columns.

What got deleted: `requests.tool_calls`, `requests.tool_results`, three compatibility views, 13 dead aggregate columns on `operator_turns`, `recompute_for_session`, the in-memory matcher, and the `truncate_for_preview` / `truncate_utf8_safe` helpers (inspection-fidelity scar tissue removed in the same pass).

**Why this shape**:

- The matcher is a foreign key. Restart-stable, enforced by Postgres, no in-memory state.
- Operator turns are event-sourced and append-only. CLOSED rows never mutate, so chunks can be embedded once with no invalidation.
- New tools require no schema work. `tool_uses.input` is JSONB at exactly one place — the captured wire payload.
- Aggregates that prove measurably slow can be materialised via trigger into a cache table without re-introducing JSONB columns or recompute jobs.

### Decision: Durable Snapshots via a Single Write at Completion

**Problem**: SSE content-block rows (`responses.stream_blocks`) need a parent row to FK against, but the parent row's terminal data (status, stop_reason, token_usage) is only known when the stream completes. The earlier two-phase write (a stub row on arrival, an UPDATE at completion, introduced in pre-squash migration `20260516000001`) wrote each request twice and left `Pending` rows behind when the process died. mike#752 replaced it.

**Single write**: a request is INSERTed into `requests.requests` exactly once, when it completes or aborts, with every column final (status, `completed_at`, `request_number`, `predecessor_request_id` and `predecessor_rule_id`, `agent_instance_id`, `operator_turn_id`, `intercepted`, `correction_request_id`, `sent_envelope`, `sent_message_count`). Nothing on the capture path UPDATEs it afterwards.

- **Arrival** — `capture::insert_stub_and_mint_id` → `RequestStore::capture_request_stub` / `insert_request_stub_to_db` (`store/request_stub.rs`) links the thread, reserves the request id from `requests.requests_id_seq` through an in-memory block allocator (`PersistHandle::reserve_request_id`, `persistence/request_ids.rs`, 64 ids per `nextval` batch), holds the request's row in the row gate (`persistence/row_gate.rs`), admits the session (`admit_capture_session`, `persistence/request_admission.rs`: sessions row, `last_status` `'Pending'`, new-session set-up) and gives the request its send-order number from `SessionMeta::next_request_number`. No request row is written. If no id can be reserved the request gets a fallback id and is deferred through the `capture_retry` ledger; its write reserves a real id at completion.
- **While in flight** — the request lives in the `RequestStore`. Stream blocks are held on it (`InterceptedRequest::stream_blocks`, `HeldStreamBlock` with `arrived_at`); tool uses and agent dispatches are no longer written from the stream updater.
- **Completion** — `RequestStore::snapshot_terminal` (`store/terminal_snapshot.rs`) calls `capture_retry::record` → `PersistHandle::record_request` (`persistence/request_record.rs`): one transaction that admits the session, locks the session's request numbering, plans the inline agent instance and the message bridge and predecessor, decides the operator turn (`request_record_turn.rs`), INSERTs the row, then writes the instance, the dependent rows (system prompt, tools, messages, sent messages, deltas, tool uses and dispatches, the held stream blocks, tool results, work items, worker producer ids, prompt lane), the `responses.responses` row (for SSE, the body is assembled inside the same transaction; `stream_blocks_gapped` records incomplete block capture), diagnostics, the error row and the turn rows. Migration `20261229100000_requests_turn_and_instance_fk_deferred.sql` makes `requests_operator_turn_id_fkey` and `requests_agent_instance_id_fkey` `DEFERRABLE INITIALLY DEFERRED`, so the request can name a turn or instance inserted after it.
- **Unplaced session** — a Claude Code request of a session still `unresolved`, with no registration and first seen under 60 s ago, is held in memory (`RequestStore::hold_for_placement`, `store/placement_held.rs`) until the registration that places it finishes, the 60 s run out, or shutdown, so its row is written with the placed project and placement repoints nothing (mike#763; see REQUEST_FLOW.md).
- **Retry** — a temporary failure is retried by `capture_retry` (1 s doubling to 60 s, giving up after 30 minutes); `/api/health` counts waiting and unrecorded captures. A refused write is counted as unrecorded.
- **Held subagent requests** — a subagent request whose agent id has no known dispatch yet is held in memory (`RequestStore::hold_for_dispatch`, `store/held_requests.rs`) until a later request resolves it, at most 10 minutes (`HOLD_LIMIT`) or until shutdown; past the bound it is written with no turn and `reconcile_dispatch_results` fills the turn later.
- **Other writers** — writes that reference an in-flight request (prompt-kind classification, steering stamps, the mailbox request link, push-carrier stamps, lesson injections, supplied items, proxy compaction contexts, response intercepts, intervention trigger ids, `mark_intercepted`, the response hook) wait for its row through the row gate (`PersistHandle::after_request_row` / `defer_until_request_row`).
- **Readers** — `GET /api/sessions/{id}/requests` and `GET /api/requests` merge in the session's in-flight requests from the `RequestStore` (`crates/mike/src/api/handlers/in_flight_requests.rs`); the stream chunks endpoint and accumulated text read the held blocks for a request whose row is not written yet.

`insert_request_initial` (`IdMode::Ensure`) and `snapshot_request` remain for the repair and backfill paths and tests.

**Abort and shutdown**: `close_aborted_request_in_db` (`store/persistence/request_lifecycle_close.rs`) writes the row once with the `error` status and the cause's message ("client cancelled", "stream aborted", "upstream failed before a response", "proxy shut down during the request"), which readers render as `Error: <message>`; it closes the session's open operator turn without stamping an outcome, so the turn keeps the default `unknown` until the judge grades it. `close_aborted_request`, `flip_pending_to_error`, `recover_stale_pending_rows` and `run_crash_recovery` are removed: no `Pending` row is written, so there is nothing to sweep at boot, and `Pending` rows from before the change stay as they are. On graceful shutdown `RequestStore::write_open_requests_at_shutdown` (called from `crates/mike/src/serve/mod.rs` before the tracker drain) releases every held subagent request and writes every still-open request as aborted. A hard crash loses the requests that were in flight.

**Body storage**: Postgres holds inline bodies and normalized content, with compaction/reconstruction and provenance as described in §10. No content-addressed filesystem blob store is used.

### Decision: Layered Config via figment (env + CLI)

**Choice**: `ProxyConfig` loads from a 4-layer figment pipeline. Defaults → the installation's `config.toml` → `MIKE_*` env vars → CLI flags. Earlier layers provide defaults; later layers win on conflict. No `.env` is loaded by the binary.

**Why figment over ad-hoc merging**:

- Precedence is named and documented by the library, not by ordering of manual if-let chains
- A missing config file is not an error: the file layer is empty and the defaults apply, and `/settings` takes over once the proxy is running
- `MIKE_*` env provider handles the prefix strip and case-folding without us rewriting it

**Operator surface**: `print-config [--shell]` and `migrate-check`. Without `--shell`, `print-config` prints the boot config, then the stored runtime overlay (secret-looking keys redacted), or a line saying the overlay is unavailable and why; the boot block alone does not show what a running session got. `scripts/start-proxy.sh` sources the Rust binary as its authoritative source via `eval "$(mike print-config --shell)"`. `mike serve` applies pending migrations by the same rule `migrate-check` reports: a pending migration that sorts below one already applied is refused at start (`migrations::run_patient`), and `scripts/deploy-release-build` runs the candidate's `migrate-check` before it installs anything, so a refused build is never left installed for the next restart to start.

**`persist_enabled` defaults to `true`** (asserted by a unit test) — not because of any default-on policy, but because capture *is* the product. A mike that does not persist has nothing to inspect, so persistence-off is the deliberate exception (`persist_enabled = false` / `MIKE_PERSIST_ENABLED=0`) rather than the safe starting point. A missing or unreachable `MIKE_DATABASE_URL` with persistence still enabled is a boot-time failure (`AppState::new` fails fast), not a silent fallback to in-memory mode — see §7 and the launcher's DB preflight in `scripts/start-proxy.sh`.

### Decision: Request Body Filter (Reduce Token Waste)

**Problem**: Claude Code injects a large system prompt (30–40 KB) and a set of `<system-reminder>` blocks in the first user message on every request. Much of it is static boilerplate the operator doesn't need the upstream model to see: hook success pings, MCP tool listings, skills enumerations, session-start reminders. Forwarding it verbatim wastes tokens and increases latency.

**Design**: An optional, transparent transform applied to the JSON body of `/v1/messages` requests before they are forwarded upstream. The filter walks `body["system"][]` and every `body["messages"][*]["content"][]` and applies a list of rules first-match-wins per `{type: "text"}` block.

**Rule shape**:

- `kind = "text_substring"` — case-insensitive substring of `block.text`
- `kind = "xml_tag"` — `block.text.trim()` wrapped by `<tag>...</tag>` (attributes allowed)

Each rule pairs the matcher with `drop`, `replace`, or `append`. First-match-wins per block. `drop` rules MUST have no `text` field; `replace` / `append` MUST have non-empty `text`. Enforced at deserialize-time and via `FilterRule::validate()`.

**Byte-identity caveat (request side)**: the filter serialises the parsed request again, so JSON formatting can change outside the matched text block. Signed thinking content must remain untouched; the text-only walker does not itself rewrite those blocks. The SPA rule badge describes matching, not a proof of upstream acceptance or cache reuse.

**Safety**: Any non-fatal failure returns `FilterOutcome::Unchanged` — the proxy never drops a request due to filter failure.

**Stored vs. sent**: Pre-filter bytes are at `GET /api/requests/{id}/body/request`; the sent view is at `GET /api/requests/{id}/body/request_sent`. Consult reconstruction metadata and the transformation manifest: compacted originals can use canonical JSON, and unsupported sent-envelope mutations can fall back to the original view with a warning.

**Scope**: a rule is scoped by `project_id`. A rule with a `project_path` and no `project_id` has unresolved scope and never applies; only a rule with neither is global (§4.1).

**Live updates**: `AppState.filter_config: Arc<ArcSwap<FilterConfig>>`. Rules are not read from the config file at all — they live in the `rules.rules` table and are mutated at runtime through `FilterService`, which owns every CRUD path (inspect API / MCP `*_filter_rule` tools). Each mutation writes the DB and then does `load_full → mutate → store` on the ArcSwap, an atomic swap — in-flight requests see the old config for their lifetime, the next request picks up the new one. On boot the ArcSwap is seeded from the table (or stays `FilterConfig::default()` empty when persistence is disabled). A write from any process bumps the `filter_rules` generation in `memory.change_generations`, and the service reloads the table when it moves. There is no config-file mtime poll.

### Decision: Prompt Composition Pipeline

**Problem**: Claude Code's `system[2].text` is the agent identity prompt — a 10–80 KB body that is supposed to be stable per agent class but in practice fragments across sessions because of harness-injected volatile lines (billing headers carrying `cc_version`, `cch=...`, etc.). Operators want to (a) classify each request by agent class regardless of those harmless variations and (b) optionally rewrite the body for that class without breaking Anthropic's prompt-cache key.

**Design**: A second request-body pipeline that runs **after** the filter pipeline on every `/v1/messages` POST. Composer logic lives in [`crates/mike-features/src/compose_prompt/`](../crates/mike-features/src/compose_prompt/).

**Class identity**: every captured request gets a `prompt_sha256 = sha256_hex(system[2].text)` after the volatile-line registry strips harness-injected lines from block 2. Stored canonically in `system_prompts.system_prompts` (`id bigint` PK; `prompt_sha256 TEXT UNIQUE`).

**Locked-in semantics**:

1. **First-of-session composition.** The composer authors the prompt for the FIRST request of a session. Subsequent requests in the same session take the byte-identical Passthrough path so Anthropic's prompt cache stays hot.
2. **Skip-haiku gate.** Title-sidecar requests (haiku model + title-gen markers) are always Passthrough and DO NOT consume the session's "first composable" slot. The opus main-agent that follows is the composable target. Implemented via the parallel `composable_session_index` on `RequestStore`.
3. **Byte-splice rewrite, not parse-and-reserialize.** `compose_template` finds the original `system[2].text` value's JSON-encoded form inside the raw body bytes and substitutes it with the composition's text encoded the same way. Every byte outside that one string-value range survives untouched. Anthropic's prompt-cache key + `{type: ephemeral, ttl: "1h"}` placement on block 2 are not disturbed.
4. **Fail closed.** Failure modes (signature mismatch, parse error, splice find-string miss) return `Passthrough`.

**Pipeline order**:

```
Capture original body → Filter → Composer (against post-filter) → Forward upstream
```

Filter is operator-authored mutation; composer's `prompt_sha256` is computed against post-filter bytes because that is what Anthropic sees and what Anthropic's cache key is computed against.

**Composer modes (per-class)**:

- **`observe`** (default): classify, stamp `prompt_sha256`, do not rewrite bytes.
- **`template`**: byte-splice substitute block 2's text on the first non-title-sidecar request of each session.
- **`replace`**: full all-3-blocks rewrite. **Gated for V2** — rejected at API layer with 400.

**Cache discipline**: `Arc<ArcSwap<HashMap<String, Composition>>>` on `AppState`, seeded at startup, refreshed atomically after every CRUD write. Same pattern for `Arc<ArcSwap<Vec<VolatilePattern>>>`.

**Schema**: 5 normalised tables (`system_prompts`, `prompt_compositions`, `request_system_prompts`, `prompt_composition_revisions`, `volatile_line_patterns`). See [`SCHEMA.md`](SCHEMA.md) §"Prompt Composition" for full details.

**Out of scope (deferred)**: response modification hooks, A/B prompt variant assignment, `replace` mode end-to-end with cache-control preservation, agent identification drift-detection (tracked in [issue #155](https://github.com/temet-ai/mike-private/issues/155)).

### Decision: Proxy-Native Agent Memory System

**Problem**: Claude Code's `# Persistent Agent Memory` block (~8 KB of verbatim prose) is injected into every sub-agent's `system[2]` at runtime, explaining how to write MEMORY.md files. For `frontend-developer`, block 2 grew to 47 KB — the memory instruction combined with accumulated MEMORY.md content exceeded the persona itself. At observed session volumes (1,870+ requests, mix of agents), the cost is measured. Two compounding failure modes: token waste and unbounded file growth with no proxy visibility (zero lessons recorded in the proxy DB despite thousands of requests).

**Historical Step 0 — Template compositions + filter fallback (2026-05-21)**. The composition pipeline's `template` mode gives each agent a leaner block 2. The full PAM instruction is stripped and replaced with a 2-sentence `record_lesson` stub. At that time, three template compositions were registered against the then-active `prompt_sha256` for `rust-developer`, `frontend-developer`, `ui-designer`. **Filter rule 1b** is a catch-all: any agent whose block 2 still contains the full PAM header has it replaced with the 2-sentence stub. Token savings: 14–33 KB per request per agent.

**Sha256 staleness**: template compositions match on `sha256(system[2].text)` of the incoming block. Every time an agent's MEMORY.md grows, block 2 changes and the sha256 changes — the composition stops firing. The anomaly feed surfaces new unknown sha256s.

**Steps 1–5 — Staged memory pipeline (Phase 15)**. Three stages analogous to human memory consolidation: RAW (in-session scratch, NOT injected) → DAILY (deduplicated, injected at session start) → LONG_TERM (stable project conventions). Embeddings computed once on RAW → DAILY promotion via the embedding server (`embedding.model`, `embeddinggemma` by default, 768-dim) and reused for all subsequent comparisons. A lesson the embedder refuses is retried on its own, and an embedder that does not answer makes the project wait at most ten minutes, and a machine that cannot connect to it leaves the project to the others; other retrieval surfaces can fall back to text search.

Each project is consolidated by one machine at a time, through a claim in `state.project_work`, so a hanging project delays no other and no machine repeats another's work ([`SCOPED_WORK.md`](SCOPED_WORK.md#project-lesson-consolidation), mike#799). Three loops share the toggle: `lesson_consolidation` embeds and promotes per project, `lesson_worker` keeps the installation's upkeep and vector repair, and `lesson_cache` refreshes what sessions are given without ever calling the embedder.

A fourth worker, `project_review`, reviews each project's lessons from what its sessions did with them, through the same claims with purpose `memory_review`. It looks every 15 minutes, makes at most one model call per review, and is gated by `judge_lessons` ([`SCOPED_WORK.md`](SCOPED_WORK.md#project-lesson-review), mike#800).

The `lesson_worker` toggle defaults **on** and maintains lesson state/cache, but consolidation can call the configured embedding HTTP endpoint; it is not a guarantee of zero network traffic or zero cost. Session lesson injection is separately gated by `reminders.inject_lessons`, the session-own-lane check and a non-tool-loop request. The `reminders` master toggle controls diagnostic reminders, while `agent_lessons` separately controls persona lesson injection. These injection paths default off.

All of Steps 1–5 are implemented: `record_lesson` / `list_lessons` / `delete_lesson` MCP tools, `recall_project_context`, the `memory.lessons` table (`stage_id` FK to `memory.lesson_stages` for RAW/DAILY/LONG_TERM/ARCHIVED, `agent_id` FK to `agents`), pgvector + `recall_similar_turns` (config-gated), DB NOTIFY infrastructure, `lesson_worker/` (RAW→DAILY→LONG_TERM consolidation), and the `apply_session_lessons` injection callsite in the reminders pipeline (§4). The `embedding vector(768)` column exists on `lessons` (migration `20260613000003_embedding_nomic_768.sql`).

### Decision: Session Judge (per-session outcome/quality — issue temet-ai/mike-private#24)

**Problem**: The eval harness wants to grade whole *sessions* (not just per-turn outcomes) and mine low-scoring sessions as improvement targets. Per-turn labels (`memory.operator_turns.outcome_id`) exist but answer a different question; there was no session-level quality signal.

**Design**: A background LLM judge (`judge_worker.rs`, modelled on `embed_worker`) polls settled sessions (`last_seen` older than `min_session_age_secs`) that have no verdict yet for the current `(judge_model, rubric_version)` — a `NOT EXISTS` anti-join, never a per-row sha lookup. For each, it builds a bounded turn digest and calls the judge model via the shared `OpenRouterClient`, then writes a `session_judges.verdicts` row (`outcome_id` → `success|partial|failure|unknown`, `quality_score`, full `rationale`, **`judge_model` + `rubric_version`** for reproducibility/re-runnability). Re-runs append rather than overwrite; the latest verdict wins via `DISTINCT ON` in the `session_quality_v` view.

**Exposure**: the latest verdict is surfaced two ways — `quality` on `get_session_overview` (per session) and `session_outcome`/`session_quality_score`/`session_judged_at` on the session list (sourced by a bounded top-1-per-group `LATERAL` in `rehydrate.rs`), so the harness can rank sessions.

**Was this turn judged?** `memory.operator_turns.outcome_id` is a projection with one writer, `project_turn_outcomes` (`store/persistence/operator_turns/projection.sql`). It reads the operator's gold labels (`eval.labels_as_of`) and the latest live verdict of the promoted bundle (`turn_judge.live_bundle_id`) and writes `reaction`, `delivery`, `outcome_source` (`judge`, `operator`, `frustration_close`, `no_verdict`; NULL means never projected), `live_verdict_id`, `outcome_bundle_id` and the legacy code, which it never sets to `abandoned`. A gold label wins over the judge. Before overwriting a pre-projection label it copies it to `memory.operator_turn_legacy_labels`. Turn close and the idle reap no longer write `outcome_id`. With `turn_judge.live_bundle_id = 0` the r3 sweep still labels turns; with a bundle id the sweep judges eligible turns (genuine, not synthetic, no agent-id start request, next message resolved or the session settled) through the v2 judge, stores the verdict and projects it in one transaction, and re-projects final ineligible turns to `unknown` / `no_verdict`. With `turn_judge.immediate` on, a subscriber to `OperatorTurnClosed` judges the turns a genuine prompt resolves after `turn_judge.immediate_delay_ms`; a machine prompt resolves nothing. `mike eval rejudge` (dry run by default) starts the one-off history re-judge in `eval.rejudge_runs`, which the server's judge worker drains within the `turn_judge.rejudge_daily_call_cap` daily admission allowance. For a whole session the marker is a row in `session_judges.verdicts`. With `session_judge.live_bundle_id` above 0 the session judge runs the v3 path (`judge_worker/session_end/`): it judges a session about 30 minutes after its ending turn settles, reads the session through `dossier::render` for the session-judge audience, labels why the session ended (`done`, `closed_in_frustration`, `cut_off_neutral`, `fleet_seat`, `unclear`, with the `fleet-seat-v1` and `done-v1` deterministic defaults the bundle enables), and writes `mode = 'live'` rows. A frustration close projects its final turn as a correction. Every session-judge call counts against `session_judge.max_attempts_per_day` per session, and the `judge_call_loop` alarm fires when calls outrun verdict rows. `mike eval run --role session_judge`, `mike eval gate --role session_judge` and `mike eval session-end-defaults` measure it; `mike eval rejudge --role session_judge` re-judges history once.

**Turn judgement ownership.** Immediate, sweep and history callers acquire a PostgreSQL session advisory lock for the bundle and turn before refreshing eligibility, backoff and the matching verdict. A stale selection is skipped; changed next-message evidence can still be judged. The existing expiring claim leases remain selection hints. Ownership lasts through verdict persistence, uses no open transaction during the model call, and releases explicitly on completion; cancelling the task drops its dedicated connection. Each persistence handle shares capacity across its clones for at most two turn connections and one history connection, leaving the normal eight-connection pool available. A separate run lock covers history status, allowance and batch execution for turn and session history. All judge runtimes sharing a database must adopt this protocol. A provider can already have accepted a request when the ownership connection fails, so recovery can repeat that external call. The daily turn-history counter measures persisted matching verdict rows as described in [Configuration](CONFIGURATION.md#turn-judge-promotion-runtime-settings).

**Fail-closed + default-off**: the `session_judge` toggle (and its per-turn sibling `judge_worker`) defaults **off** and is UI-settable (`/settings`). It sends session digests to a third-party model, which is content egress, so it is opt-in for the same reason the steerer fleet is (§4.6). Whether the toggle is off, persistence is unwired, or no OpenRouter key is present, the worker no-ops — it never panics and never touches the forward path.

**Offline judge evaluation (`eval/run`, `eval/score`, `eval/gate`).** `mike eval run` judges a fixed label set (JC07 labels as of a moment, gold over relayed over seed, single-model census labels excluded) with one configuration, records each verdict in `memory.turn_verdicts` with `mode = 'eval'` and an `eval.run_items` row, and scores the run (per-class precision and recall, kappa, Horvitz-Thompson weighted figures, a stratified bootstrap seeded from the run id). Calls bill the `eval` LLM role, whose default share is 0 so it draws only on the unguaranteed pool; the CLI checks the shared daily ceiling, the eval allowance and the run's `--max-usd` before every item, pauses with exit 3, and `--resume` continues the same run from its frozen bundle. `mike eval gate` compares a candidate run with a baseline on the same label hash: complete runs, holdout floors (corrected precision 0.85, recall 0.65), paired non-regression within the noise band, controls, and at most three gates per holdout batch without an override; a holdout pass records the gate on the candidate's bundle and never promotes it. `--rule e-slice` applies the JC00e slice rule on dev.

**Judgement metrics and alarms (`eval_metrics/`).** A worker spawned with the other background workers ticks every 15 minutes. Each tick reads the `eval.rollup.*` and `eval.alarm.*` settings (`eval.rollup.enabled` off skips everything), evaluates the operational alarms (`unjudged_backlog`, `judge_stalled`, `budget_refusals`, `change_without_gate`) and upserts their episodes, and on the first tick at or after `eval.rollup.hour_utc` runs the day's rollup in one transaction (claimed by `(for_day, sql_version)`), then the daily alarms (`label_mix_shift`, `gold_label_by_agent`). All of it is SQL over captured rows: no LLM call, no egress. `mike eval rollup|rates|alarms` runs the same SQL from the CLI; `alarms backtest` reconstructs an alarm as of past days or hours and writes nothing. `GET /api/eval/rates` and `GET /api/eval/alarms` return whole rows; `PATCH /api/eval/alarms/{id}/acknowledge` is the SPA's.

**Steerer evaluations, rollout and delivery.** `run_steerer_loop` records one `steering.evaluations` row per steerer past its invocation gate and resolves it on every exit (abstention, refusal, decline, fire, shadow would-fire). A steerer's `config.rollout` is `live` (default) or `shadow`; live steerers run before shadow ones in every window, and a shadow steerer never delivers. The evaluation's turn comes from the trigger request (its own turn, else the latest earlier turn of the session), and the steerer's `llm.calls` rows and fires carry that session and turn. `config.class = "efficiency"` marks an advisory steerer: at most one note per `min_interval_secs` (default 1,800) per session, none again within `advice_memory_hours` (default 24), none when `config.requires` is unmet, delivered by append rather than a push, and with no reply demand. A fire on an agent's request is addressed to the parent (`addressed_to = 'parent_for_actor'`). `PATCH /api/steerers/{id}` merges `config` into the stored object (`config || $new`), so keys a caller does not send survive; setting a key to JSON `null` removes its effect. The quiescence sweep evaluates only steerers whose config sets `quiescence_after_secs`.

**Every verdict is recorded.** The live turn sweep writes a `memory.turn_verdicts` row (`mode = 'live'`) in the same statement that stamps `operator_turns`, with the exact user message it sent and the call's usage; if another writer labelled the turn first the verdict is still kept, with `projected = false`. The stamp and the verdict carry the effective rubric version: `r3-2026-08-29` with the built-in prompt, `r3-2026-08-29+<first 12 hex of sha256>` when `judge_worker.system_prompt` holds a different text, so a prompt edit is visible in the label history. The two-axis judge (`analysis/judge/{rubric,two_axis,input_v2,run_v2}.rs`, `judge_worker/v2_judge.rs`) reads the operator's next genuine message from `memory.turn_facts`, cuts the assistant text at `text_cut_at` (builder `judge-input-v2.1`; `judge-input-v2.0` keeps the untrimmed shape) and returns a reaction and a delivery; its callers write `shadow` or `eval` rows and never touch `outcome_id`. `GET /api/operator-turns/{id}/verdicts` and `GET /api/turn-verdicts` return the rows whole.

**Where it is managed (2026-08)**: both judges — this one and the per-turn judge in the same file — are configured on `/settings/workers`, not on `/settings/steering` where their switches first appeared. They call the same OpenRouter model the steerer does, which is why they were grouped there, but neither writes into a live session: they read finished work and record a verdict. The page exposes each judge's model, its system prompt, and its batch/age/threshold settings. Model, prompt, batch size, settled-age and digest size are re-read at the top of every sweep or poll (`resolve_turn_judge_runtime` / `resolve_session_judge_runtime`, `SettingApplies::NextCycle`), so an edit takes effect within one interval; the loop timers and the HTTP timeout are built once at spawn and stay restart-only. An empty prompt setting means the compiled prompt, so clearing the editor restores the built-in rubric rather than sending an empty system prompt.

### Decision: Machine State Decides Where Work Runs

temet-ai/mike#628. Each machine records in the database whether it is up, which build it runs and
what it can run. A worker role then goes only to a machine that can run it, a machine that stops
gets its roles taken over, a side call skips models this machine cannot reach, and a shared model
setting that no machine could run is refused when it is saved. `mike machine list` shows every
machine's state; a deploy waits on `mike machine wait` until the machine reports the new build.

**Problem**: a machine held a lease whether or not it could run the role (a missing CLI, a rejected
key, a provider its build did not know), and a machine that stopped kept its leases until they timed
out. Nothing said which machines were up or what they could run, a machine's name was rewritten by
whichever build upserted it last, and a deploy could not tell whether the new build had started.

**Design** (`crates/mike-base/src/machine_state/`; tables in [`SCHEMA.md`](SCHEMA.md#projectsmachines)):

- **The join** (`machine_state::join`, called from `crates/mike/src/serve/machine_join.rs`). Before
  the startup sequence, with persistence on, `serve` reads the machine uuid from `machine.json` and in
  one transaction writes the `projects.machines` row (named after the hostname on insert only, or
  `<host>-<4 hex>` when another machine has that name; an operator's name is kept by the
  `machines_guard` trigger), marks every provider this build knows in `projects.machine_capabilities`
  and deletes the others, and deletes this machine's `llm.worker_leases` rows for roles not in
  `worker_roles::names()`. It then sets `PersistHandle::host_machine()`, the one host-machine handle
  every reader uses. A failed join stops `serve`. Location registration and repository adoption no
  longer write the machine row; they refuse a machine that has not joined.
- **The heartbeat** (`heartbeat.rs`). After the boot row is written, `serve` awaits one beat and then
  spawns a task that sets `state.boots.heartbeat_at` every 60 s (`HEARTBEAT_SECS`). A machine is up
  while its newest boot's heartbeat is under 180 s old (`state.machine_beat`, `state.machine_now`). A
  machine whose own last successful beat is more than 120 s old (`FENCE_AFTER_SECS`) fences itself:
  it holds no worker role until a beat succeeds, so a machine cut off from the database does not
  keep running roles that others now count as free.
- **The probe pass** (`crates/mike-features/src/machine_probe/`, spawned from `serve/workers.rs`
  with a database). A full pass runs at boot and every 10 minutes (`PROBE_PERIOD_SECS`): `cli:claude`
  from the cached `claude auth status`, `cli:codex` and `cli:agy` from their login checks,
  `key:openrouter` from `GET {base}/key` (`llm/openrouter/key_probe.rs` in mike-base; a 403 saying
  "Key limit exceeded" reads `key limit exceeded (403)`), `endpoint:local_llm` and `key:local_llm`
  from `GET {llm.local.url}/v1/models` with the key from `llm.local.api_key_env` (5 s; a 401 or 403
  marks the endpoint up and the key not ok, no answer leaves the key unwritten), and
  `endpoint:embedder` and `endpoint:reranker` from their health checks. It writes them with
  `record_capabilities`, which also drops the lease gate's memo. A side call or LLM call that fails
  nudges the matching capability (`machine_state::nudge_after_failure`, called from
  `SideCallChain::note_failure` and the OpenRouter client's final failure; a refusal nudges nothing)
  on a process-wide `Nudges` set. The pass loop's `Nudger` runs at most one extra pass of that
  capability per 2 minutes (`NUDGE_FLOOR_SECS`), the gap doubling to 4, 8 and 10 minutes while it
  keeps reading false and returning to 2 when it reads ok. The provider checks behind
  `/api/llm/providers`, `/api/capabilities` and the steerer key verify also write what they find
  (`record_found`, spawned, the same answer skipped for 60 s). `/api/health` reads the sidecar's
  `proxy-forward/<version>+<sha> health` User-Agent and spawns `record_sidecar` at most once a
  minute, never waiting on the database. Detail text never holds a key.
- **The role registry** (`crates/mike-base/src/worker_roles.rs`). `KNOWN_ROLES` lists every leased
  role with what it needs: `Models` (the setting keys whose model must run here, with the tier used
  when a key is empty), `Chain` (model-chain capability requirements, from `side_calls.models`), `Embedder`,
  `Reranker`, `ClaudeCli` (the Wright engineer, conversation and watch, and memory review) or `None`.
  A role missing from the list is not known to the join, which deletes its lease rows.
- **The lease gate** (`store/persistence/worker_leases/gate.rs`, `worker_role_admission`). Before a
  claim, `may_hold` gives `Yes`, `Unknown` or `No(reason)` for the role on this machine, kept 30 s
  and dropped when capabilities are recorded. A model's verdict (`Capabilities::can_run`) is
  `Unknown` while the machine has no `provider:` row, `No` when the build does not know the
  provider, and otherwise the verdicts of the provider's capabilities together (`provider:openrouter`
  needs `key:openrouter`, `claude` `cli:claude`, `codex` `cli:codex`, `agy` `cli:agy`, `local`
  `endpoint:local_llm` and `key:local_llm`; a capability with no row is `Unknown`). A model role
  also reads `No` when the role's or the provider's breaker has been failing for 10 minutes or more.
  Either reads `Yes` again 20 minutes after its last failed call, so one call can clear it.
  On `No` the machine hands the role back by deleting its own lease row and does not claim; on `Yes`
  or `Unknown` it claims as before. The claim also takes a row whose holder is down or behind: the
  machines `state.machine_beat` marks stale and `state.machine_build` marks behind, read at most
  every 30 s (`YIELDING_LIST_FOR`).
- **The build rule** (#687, `state.machine_build`, `gate::behind`). Builds are ranked by their HEAD
  commit time, recorded per boot as `state.boots.build_committed_at` (NULL for a dirty tree or a
  `dev-build`/`mbx-build` identity). While a ranked build beats on some machine, a machine whose
  newest boot is unranked or older is behind: before `may_hold` it hands back the role, claims
  none, and logs once that a newer build is running. Other machines take its leases like a down
  machine's, so a build from before #687 loses its roles too. Machine state shows `behind` and
  `newest_build_sha` (`mike machine`, the Machines page).
- **The side-call chain capability** (`chain_verdict_among`). Roster execution is admitted
  only while the machine can run some link of `side_calls.models` whose breaker has not been failing for 10
  minutes. It reads `No` when another up machine with known capabilities can run an earlier link of
  the chain and the capabilities that decide that link have read ok for 20 minutes (two probe
  periods), so eligible executors prefer a machine whose better first link has been steady. The list of
  machines comes from `state.machine_now`, kept 60 s.
- **The chain filter** (`SideCallChain::from_models`, `crates/mike-base/src/llm/side_call.rs`). When
  this machine builds its side-call chain it leaves out every link its capabilities read `No` for,
  logs each at debug and keeps them with the reason in `left_out()`. A link that reads `Unknown`
  stays in.
- **The settings write check** (`crates/mike-features/src/settings/capability_check.rs`, called by
  `SettingsService::set_checked`). A shared write (not a per-machine one) of a model setting, the
  decisions model, `side_calls.models`, the provider key or a tier slot is checked against the up
  machines in `state.machine_now`. It is refused, with HTTP 409 and `setting '<key>' was not saved:
  …`, when an up machine's build does not know a provider the value names ("deploy a build that does
  first"), or when no up machine can run the value (for the chain, no link on any machine). Otherwise
  it is stored, and `SetOutcome.not_run_on` names each up machine that reads `No` or `Unknown` for it,
  with the reason.
- **Other readers of machine state.** The conditions list (`list_conditions` and `with_machines` in
  `crates/mike-fleet/src/store/persistence/conditions/ops.rs`) carries each condition's
  `machine_name` and, for an armed condition, `machine_down` when its machine's heartbeat is stale.
  Wright's live-run reconcile (`elsewhere` in `crates/mike/src/wright/investigate/reconcile.rs`)
  closes a run on another machine when that machine's mike restarted after the run started or has
  stopped writing its heartbeat, without waiting for the run's deadline.
- **The CLI and the deploy wait** (`crates/mike/src/config/subcommands/machine.rs`). `mike machine
  list` and `show` read `state.machine_now`; `mike machine name` renames a machine as the operator;
  `mike machine wait --build <sha> [--self | --machine <name|uuid>] [--timeout 180]` exits 0 when that
  machine's newest boot carries the sha and a heartbeat under 180 s old, and 1 on timeout.
  `deploy-proxy.sh`, `start-proxy.sh`, `deploy-arm-local` and `deploy-ha` call it through
  `scripts/lib/machine-wait.sh`, which skips the wait with a notice when the binary has no `machine`
  subcommand or no sha is known.

A machine is up only on its heartbeat (#671 removed the lease and recent-call fallbacks kept for
builds older than #628). A machine that has not yet written its capability rows knows no provider:
every capability verdict for it is `Unknown`, and the settings write check does not refuse a value
because of it; it shows as "has not reported what it can run".

### Decision: Mike State Records What Each Running Mike Has Loaded, Runs and Depends On

temet-ai/mike#629. Each running mike records the settings version it has loaded and the
restart-only settings waiting for a restart, whether its config listener and change feed are up,
each worker's last run or the reason it skipped or did not start, and the condition of the
database and of OpenRouter credit. One view, `state.mike_now`, puts these together per machine, and
`state.worker_roles` gives each leased role one status. `/api/health`, `/api/capabilities`, `mike
doctor`, `mike print-config --machine` and `mike migrate-check` read them. A session keeps the
toggles of its first request when mike restarts.

**Problem**: toggles and settings were two overlays loaded separately, with a 10 s settings poll
(`settings_memo.rs`), and nothing said which version a machine had loaded or whether a changed
restart-only setting was still waiting. A restart froze every running session again at the values
of the moment. Worker status lived in per-process maps (the `memory_workers` status map,
`scheduled_jobs/status.rs`, `memory_keeper/health.rs`) that a restart emptied, so a role that had
stopped looked the same as one that was quiet on schedule. `/api/health` and `/api/capabilities`
each decided "degraded" their own way.

**Design** (`crates/mike-base/src/mike_state/`, `crates/mike-base/src/worker_state/`; tables and
views in [`SCHEMA.md`](SCHEMA.md#domain-state)):

- **Settings in force and their version** (`mike_state/in_force.rs`). One `InForce` handle, an
  `ArcSwap<SettingsInForce>` shared by `AppState` and `PersistHandle`, holds the toggles, the
  settings overlay, this machine's configured rows (shared `config.settings` values overridden by
  this machine's `config.machine_settings` rows), the values of the restart-only keys as first
  loaded by this process (`applied_at_boot`), the version and `loaded_at`. `InForce::reload` reads
  the generation and the three tables in one `REPEATABLE READ, READ ONLY` transaction
  (`load_in_force_rows`) and publishes only when the new version is above the one held, or the
  machine changed; an older reload that finishes last is dropped. `subscribe()` fires on each
  publish, and `settings::running_services::run` waits on it instead of a timer.
  `PersistHandle::fetch_settings` and `setting_value` answer from the loaded rows once a load for
  this machine is in force.
  - **The version** is the `settings_in_force` row of `memory.change_generations`. Row-level
    triggers on `config.settings`, `config.machine_settings` and `config.feature_toggles` bump it
    on an insert, a delete, or an update that changes a value (for toggles, `enabled` or
    `operator_set`); an equal-value upsert bumps nothing. A write that changes nothing on this
    machine (another machine's override) still moves it. A machine is behind while its loaded
    version is below the current generation.
  - **Who reloads**: `db_listener::config_reload::reload_once` on each config NOTIFY, the settings
    and toggle services after their own write, the first load at startup (`ReloadCause::Startup`),
    and `serve::state_live::start` once the machine has joined. While the listener is not
    `connected`, `next_reload` reloads every 30 s (`BACKSTOP_WHILE_DISCONNECTED`), and the listener
    asks for a reload when it reconnects.
  - **Restart-only keys**: `SettingsInForce::restart_pending()` lists each `SettingApplies::OnRestart`
    key whose configured value differs from `applied_at_boot`. It is written to the boot row and
    shown by `/api/health`, `mike print-config` and `mike doctor`.
- **The session toggle freeze** (`crates/mike-base/src/feature_toggles/freeze.rs`,
  `crates/mike-features/src/state/toggle_freeze.rs`). A session's toggles are resolved once, at its
  first request on this machine, and recorded once. `AppState::resolve_session_toggles` stays
  synchronous and reads no database: a hit in `session_toggle_cache` returns as before, and a miss
  freezes from `InForce` with its version and spawns `record_first_freeze`, an `INSERT … ON CONFLICT
  (session_uuid) DO NOTHING` the request does not wait for. When a row already exists (another
  machine, or an earlier boot past the horizon), the stored row stands for the delivery record and
  the process logs `toggle_freeze_kept_stored` with both versions. At boot, inside the 5 s state
  boot load, `toggle_freeze::boot_load` loads this machine's freezes of the last 30 days into the
  cache, so a restarted mike keeps each session's first-request toggles; a failed or timed-out load
  logs `toggle_freeze_unloaded` and those sessions freeze again. The retention sweep deletes freezes
  older than 30 days (`retention_worker::sweep_toggle_freezes`, in batches of the orphan batch
  size). `GET /api/sessions/{id}/delivery` reads the process cache, then the table, and reports
  `frozen_version`, `frozen_machine`, `in_force_version` and a basis of `process`, `stored` or
  `unknown` (a session frozen before this change).
- **Worker records** (`worker_state/`). Every loop spawned by `serve/workers.rs`, and each
  scheduled job as `scheduled_job:<job>`, has a `WorkerSpec` (name, optional role from
  `KNOWN_ROLES`, `Cadence`: `Every`, `Window`, `WindowOnce` or `Event`, and an optional loop `tick`
  when the loop wakes more often than its cadence, as a scheduled job's 60 s tick does) and one
  `WorkerRecord` that writes `state.workers`. The record interval and the lease timeout follow the
  loop's tick; the cadence decides when a run is due. The record's calls are `started`, `ran`,
  `ran_with(RunResult)`, `skipped(Skip)`, `refused(Refusal)`, `quiet_until`, `waiting`, `alive`,
  `failed` and `due`; `Skip` and `DueReason` are closed lists. A routine write goes through the
  state writer when the outcome, the skip reason or the result's reason changes, otherwise every `record::write_every`: half the record interval, capped at 60 s. A record
  with the 60 s minimum interval (most loops that wake every minute or faster) therefore writes
  every 30 s; one with a longer interval writes once a minute. Each write stamps `updated_at` with
  the time it was made. A record that runs once per window (`rerank_nightly:pairs`,
  `eval_metrics:rollup`) is written on every tick of the loop that owns it, with `quiet_until` set
  to its next window between runs. While a scheduled job's script runs, the job's loop does not
  tick, so `scheduled_jobs::Worker::run_alive` beats every 60 s: it renews the job's lease
  (`lease::holds`, the same 60 s interval the lease is claimed with) and calls
  `WorkerRecord::alive`, so a job that runs longer than its 180 s lease timeout keeps both its
  lease and a live record.
  - **Idle passes.** Repeated short `ran_empty` completions and their transient `started` states
    share the record throttle. Counters still include every pass. A suppressed start that remains
    active at the record deadline is published once. Meaningful results, failures, manual/first
    runs and window completions publish promptly. Liveness does not stand in for useful progress.
  - **Refusals.** `worker_role_admission` (a role with a lease) and `executor_admission` (work
    claimed per session) return the `Refusal` that the failing check made: a `Skip` and, when the
    machine cannot do the work, the words of that check. The worker records it as `last_skip` and
    `skip_detail`. `lease_held_elsewhere` means only that another machine holds the lease. A
    scheduled job on a machine refused for another reason reads unavailable with that reason, and
    "run now" answers 409 `not_admitted`.
  - **Pass results.** `ran_with` keeps what a pass did in `last_result` (reason, counts, whether it
    stored anything, error) and moves `last_useful_at` only when it stored something.
    `supply_verdict` writes one (`supply_verdict/result.rs`): no eligible row is an empty run, a
    failed selection is a failure with its error, a provider refusal is a quota wait, and a pass
    that stored one verdict and then failed is a run that keeps the error. Verdicts judged again
    from history are counted and are never useful.
  - **Awaited finish.** For an `Every` cadence of an hour or more and for window workers
    (`Cadence::awaited_finish`), a finish is its own statement with a 2 s deadline
    (`finish_worker`), so a run that decides the next one is in the database before the worker
    sleeps. The same statement inserts the boot's `state.worker_boot_runs` row on its first finish.
    A finish that fails is kept in memory and sent again before the next run.
  - **Seeding.** When a record finds no row, the spec's seed supplies `last_finished_at` from older
    evidence, once, and the boot-run row is marked `seeded`: rerank_nightly from its newest pass
    trace (mike-knowledge), supply_verdict from its newest verdict (mike-lessons), the eval rollup
    from its latest day (mike-features), and each scheduled job from its newest `trigger =
    'schedule'` run in `jobs.runs` (a manual run is not used).
  - **Declined spawns.** A worker that returns before its loop (no client, no checkout, local
    fallback and the other `Skip` reasons) calls `worker_state::declined` once; it waits up to 120 s
    for the boot id and writes `last_outcome = 'declined'` with the reason. Without persistence it
    writes nothing.
  - **Hours.** Run, empty-run, skip and failure counts per hour are kept in memory and flushed once
    a minute when they changed (`hours::run_flusher`). Once an hour the flusher deletes this
    machine's `worker_hours` and `worker_boot_runs` rows older than 30 days.
  - **The expected set.** `serve::worker_specs::WORKERS` plus one name per scheduled job is written
    to the boot row's `expected_workers`. `mike doctor` reports an expected worker with no record
    from this boot (neither declined nor written within twice its record interval) as missing, and a
    record from this boot that nobody expects as unexpected.
  - **Role status** (`state.worker_roles`). The view reads `llm.worker_leases`, the holder's record,
    `state.machine_now` and each up machine's newest boot's `known_roles`. A record is alive when it
    was written in the holder's newest boot within twice its record interval. The first matching
    status wins:

    | Status | When |
    |---|---|
    | `retired` | No up, state-aware machine knows the role |
    | `holder_down` | The lease holder is not up |
    | `build_predates_state` | The holder's newest boot has no `known_roles` (a build older than #629) |
    | `stopped` | The holder's record for the role is not alive |
    | `off` | The alive record last skipped with `toggle_off` or `disabled_setting` |
    | `quiet_on_schedule` | The alive record's `quiet_until` is in the future, also when the lease is old |
    | `lease_expired` | The lease is older than its timeout |
    | `quota_wait` | The alive record last skipped with `usage_limited` |
    | `not_admitted` | The alive record was refused the role; `skip_detail` says why when the machine cannot do the work |
    | `running` | The record is alive, otherwise |
    | `held_by_nobody` | A known role with no lease row. It reads `off`, `quiet_on_schedule`, `quota_wait` or `not_admitted` when that is what every alive record for it on an up machine says |

    A role nobody holds gives the reason of a machine that could not take it before that of a
    machine that waited for another. `stopped`, `holder_down`, `held_by_nobody`, `retired`,
    `lease_expired` and `not_admitted` are flagged (`alerts::FLAGGED_ROLE_STATUSES`) by
    `/api/health` and `mike doctor`. `eval` has no lease since its work is claimed per session, so
    `worker_roles::names()` leaves it out.
- **Dependency facts** (`state.dependencies`, one row per machine, dependency and scope):
  - `database` (`answering` or `down`, the tier in `detail`, `affects_sessions = true`), written
    when the capture-outage tracker announces an outage or a recovery
    (`health/stored.rs::note_capture_outage`, `health/database_row.rs`); the recovery row carries
    the down period.
  - `database_load` (`ok` or `high`, `affects_sessions = false`), written by the db_cost monitor
    when its condition changes (`db_cost/load_row.rs`).
  - `openrouter_credit` (`answering` or `out_of_credit`, `affects_sessions = true`), one row per
    machine and key scope. The scope is the first 16 hex characters of the key's sha256
    (`credit::credit_scope`); the key is never stored. `credit::observe` writes when the condition
    changes and on every 402. Writers: verdict calls whose transport is OpenRouter, Jev decision
    calls, and the balance refresh. The newest observation for a scope, from any machine, decides;
    `out_of_credit` holds for 15 minutes (`OUT_OF_CREDIT_HOLDS`) and then reads unknown, and a later
    `answering` clears it. `credit::admits` refuses a paid OpenRouter call on a scope that is out of
    credit with `LlmError::OutOfCredit`, which the side-call chain treats as a hand-off to the next
    link.
- **Boot live facts** (`mike_state/boot_live.rs`, columns on `state.boots`): `known_roles`,
  `expected_workers`, `settings_version`, `settings_loaded_at`, `restart_pending`, `listener`
  (`connecting`, `connected`, `backing_off`) with `listener_since` and `last_notice_at` (written at
  most once a minute), and `feed` (`alive`, `stopped`) with `feed_since`. `db_listener` reports the
  listener through `mike_state::listener::set`, and the change-feed pump reports `feed::alive`.
  `ChangeFeed::is_fed()` is now "pump alive and listener connected", so the workers that wait on the
  feed poll while the listener backs off. The listener and feed keep each transition in memory;
  `boot_live::run` waits for `set_current_boot` and then writes whatever changed, so a transition
  seen before the boot row existed is not lost.
- **The cache** (`mike_state/cache.rs`). `MikeState` is `state.mike_now` for every machine plus
  `state.worker_roles`, read in one call with a 2 s deadline. `cache::run_refresher` refreshes it
  when the settings version moves, when this process writes a boot, dependency or credit fact
  (`cache::poke`), and every 30 s. A failed read keeps the last value with its `read_at`.
  `Cache::subscribe()` fires only when the facts differ, not on an equal refresh.
  `MikeState::roles_at(now)` is the only way to read the roles from it: a read older than two
  minutes, or none, gives "not known" with the last read time, and the facts, the state route, the
  health section and the lease row all show that instead of the old statuses.
- **The work of each actor** (`mike_state/work.rs`). `state.actor_work` is read every 10 minutes
  with a 15 s deadline, apart from the cache above, and counts as not known after 30 minutes.
  `Alerts::with_work` adds one notice for each problem; a problem never affects sessions.
- **One rule for health and capabilities** (`mike_state/alerts.rs`). `alerts::evaluate(state,
  local, now)` takes the cache and this process's own probes (`mike_state::local`: persistence,
  capture, embedding and the other health facts, each with `observed_at`) and returns `status`,
  `alerts`, `notices` and every fact. Status is `degraded` exactly when a fact with
  `affects_sessions = true` is degraded or inert. Facts that do not affect sessions (database load,
  the judge backlog, a non-steering link, the model side calls run on, the listener, the ledger, a
  pending restart, flagged roles) go to `notices`. Before the first probe the database reads unknown, a notice. `/api/health`
  computes its status with it and adds a `state` object (`read_at`, `settings`, `listener`, `feed`,
  `ledger`, `links`, `dependencies`, `roles`, `workers`, `alerts`, `notices`);
  `instance.boot_generation` stays where it was. `/api/capabilities` puts the session-affecting
  facts first and marks every row with `affects_sessions`.
- **The CLI.** `mike print-config [--machine <name|uuid>]` prints each machine's loaded version
  against the current generation (marked `BEHIND`) with its pending restart keys, then the chosen
  machine's keys from `state.settings_in_force` with source, last change and whether each applies
  live or on restart. `mike migrate-check` stays read-only and prints each machine's build and
  `binary_migration_max` against the ledger. `mike doctor` adds the findings in the user guide's
  [troubleshooting page](user-guide/troubleshooting.md#mike-doctor-reports-a-state-finding).
- `wright.check_runs.boot_id` records the mike boot that ran each check (`current_boot()`).

A boot row with `known_roles` NULL comes from a build older than #629; its roles read
`build_predates_state` and its `ledger_ahead` and `settings_behind` are NULL.

### Decision: Side Calls Do Session Bookkeeping on a Cheap Model

**Problem**: sessions kept their roster row (name, goal, next steps) by hand, on expensive turns that re-read the whole conversation, and a steering note had to remind them. On 2026-11-16/17, 29 of 47 interactive sessions had no goal.

**Design**: the roster worker (`crates/mike-launch/src/roster_worker/`) consumes durable
`state.session_work` rows while `side_calls` (default off) is enabled. Relevant closed turns enqueue
work transactionally with a two-minute settling delay. Due selection applies policy and retry state
before limiting. Each process runs at most four claimed sessions concurrently, snapshots the last
three turns, and commits the protected goal/name/next-steps update with its fence, result and processed
generation. New evidence arriving during a call remains pending. Results have a 15-minute minimum
gap; failures back off from 30 minutes to 24 hours, with eight attempts held until new input. A call
refused by a limit gives its attempt back and waits until the limit frees (`roster_worker/run.rs`,
`Stop`); the worker claims no more sessions than the shared allowance has calls left. A run
has a two-minute timeout and a five-minute claim; uncertain expired work waits before retrying.
An old binary's unfenced side-call goal update is rejected during rollout. The roster uses machine
capability admission without an installation-wide roster lease. Its completion records an event
trigger and `input_changed` due reason. See [Scoped work](SCOPED_WORK.md).

**Model chain** (`crates/mike-base/src/llm/side_call.rs`, setting `side_calls.models`): models are tried in order; the default is `local/gemma-4-12b`, then OpenRouter's flash-lite, then `claude/haiku`. A `local/<name>` model is the `Local` provider (`llm/openrouter/local_call.rs`): an OpenAI-compatible server at `llm.local.url` with the bearer key from the variable named by `llm.local.api_key_env`, called with thinking off and a JSON schema. Local calls skip the shared call limiter (it budgets paid and quota-bound models), check llama-server's `/slots` first and step aside when two or more slots are busy, and run one at a time. The other links count as role `side_call` (share 0, so only the unguaranteed pool) and use a shared fallback allowance, counted over every machine in `llm.call_admissions`: 60 calls an hour for the roster and 68 by default, which only the plain-words conditions use. A Claude link stops earlier in the same count, at 12 for the roster and 20 by default; a Claude usage-limit error opens that link's breaker for 15 minutes. Every link has its own breaker (three failures, 60 s to 15 min). A link that answers with a server error, 401, 402 (no credit left), 403, 404 or 429, times out or fails in transport hands the call to the next link; any other 4xx blames the request and ends the chain. An `agy/<model>` link (`llm/agy/`, `llm/openrouter/agy_call.rs`) runs the local Antigravity CLI on the account's own agy setup and settings, tools included, and reads its structured output; see [`CONFIGURATION.md`](CONFIGURATION.md#running-a-worker-on-antigravity-instead-of-openrouter).

When no link answers, the chain reports the error that says most (`side_call/held_error.rs`): a failure from a model that was asked comes before any refusal, the later model's failure before an earlier one, and the shorter wait of two refusals. A link paused by its breaker counts as a 60 s refusal. The same rule holds when the slow local model and the next one run side by side (`side_call/race.rs`).

**What state says**: `SideCallChain::call_route` (`side_call/route.rs`) returns the model calls run on and each earlier model that is skipped, with the reason and start from the machine's capabilities or the link's saved breaker. The roster worker decides how many sessions to claim from that route, and on every pass notes the `side_calls` fact from it (`roster_worker/state_fact.rs`), on every machine. `/api/mike/state` lists it as a notice while the first model in `side_calls.models` is skipped or the hourly allowance is used up.

### Decision: Conditions Let a Session Say "Come Back When X"

**Problem**: nothing outside a fleet could say "come back when X". A planned follow-up lived as text in a work thread's next steps and was forgotten, and a session that had to wait slept, polled or re-armed a monitor, re-reading its whole context on every wake (tether#40).

**Design**: a session registers a condition and an action with `wait_for` (`POST /api/conditions`) and ends its turn. One row in `launch.conditions` holds it, stamped with the registering machine's `machine_uuid`. The `conditions` worker (`crates/mike-fleet/src/conditions/`, toggle `conditions`, default on) runs on every machine with no lease and only reads rows stamped with its own machine. It wakes on change-feed rows for requests, sessions, mailbox messages and fleets, or after 60 s, never more than one pass every 10 s. A pass reads at most 20 armed rows whose `not_before` has come, evaluates each, and either fires the action, marks it missed when its `deadline` has passed, or leaves it. A condition that already holds fires on the first pass.

**Kinds** (`store/persistence/conditions/spec.rs`, `holds.rs`): `time` holds once `not_before` has passed; `session_turn_ended` holds when a `memory.operator_turns` row of the session closed at or after `since`; `session_ended` when its `workspace.session_registrations` row was released or reaped at or after `since`, or its lease lapsed since then; `fleet_event` when a matching `launch.fleet_events` row (run, kind, optional task and session) occurred at or after `since`; `sql` runs the caller's query as `SELECT EXISTS (...)` in a read-only transaction with a 2 s statement timeout, at most once per `check_every_secs` (60 or more), expecting rows or no rows. `since` is `not_before` unless the spec names one. A query that is empty, longer than 4000 characters or contains `;` is refused at registration with the byte position.

**Plain words** (`conditions/words.rs`, `words_prompt.rs`, `store/persistence/conditions/words.rs`): a `words` condition (`{text, session_uuid}`, text up to 1000 characters) is a statement about a watched session. The worker judges it only when the side-call toggle is on, at most once per `check_every_secs`, and only after the watched session closed a turn after `judged_through` (and after `not_before`/`since`). It reads that session's last three turns and asks the side-call chain (`side_calls.models`, role `side_call`) for `holds`, `not_yet` or `unsure` with a one-sentence reason, logged as `conditions: words judged`. An answer sets `judged_through` to when the turns were read; if no model answers, `judged_through` stays as it was and the condition is judged again on a later pass. On `unsure`, mike mails the watched session once (`asked_at`), quoting the condition as data and asking for a one-line answer in its next reply; that reply is a new turn and leads to the next judgement. `holds` fires the action like any other kind, and a deadline still fires it as missed.

**Actions** (`conditions/fire.rs`, `decide.rs`, `body.rs`): `message` mails the target session and pushes it; `return` mails a live session whose last request was within the hour (its prompt cache is still warm), starts a new session on the work thread instead of waking a live session idle longer than that when the condition names a thread (a push would rewrite the whole conversation's cache, while a new session reads only the thread's state), mails it otherwise, resumes (`--resume <session>` in its last folder) one whose last request was within 60 minutes, and otherwise starts a new session; `start` starts a session in `folder`, or the target's last folder, named `<thread>-wake` with the first line of the brief as its goal. The delivered text opens with one line saying which condition fired, its kind and whether it held or its deadline passed, then the brief, then, when the condition names a work thread, that thread's title, tldr, where we are, next up and newest brief entry, labelled as data. `outcome` records `via` (push, mail, resume, start), the launch and session when one was started, and `missed`.

**Failure**: an evaluation or action error records `last_error`, bumps `attempts` and sets `next_attempt_at` 1, 5 and 30 minutes ahead; the fourth failure makes the row `failed`. Firing is at most once: the worker first claims the row (`fired` or `missed`, `outcome` `{"via": "claimed"}`), then runs the action and records its outcome. A failed action puts the row back to `armed` with the backoff above. A crash between the claim and the action leaves the row `fired` with `via: claimed` and no launch, which is visible on the row, rather than starting a second session.

**Where it shows**: `list_conditions` (`GET /api/conditions`) filters by thread, state and registering session; `cancel_condition` (`DELETE /api/conditions/{uuid}`) stops an armed row. There is no habit-catching hook yet (slice 3).

### Decision: One Dossier Renderer for Every Model's View of a Session

The turn judge, the session judge and the steerers share the dossier view/render pipeline.
`dossier::render::render(persist, session_db_id, as_of, audience, budget)` loads inputs, then
`render_inputs` performs pure rendering (`crates/mike-features/src/dossier/{view,render}/`).
The loader reads only what the audience may see (`Needs`), as of a moment T, and the renderers are
pure: no clock, no IO, every list ordered by (time, id). `inputs_digest` hashes the canonical
inputs, so the same session, moment and mode give the same bytes; `renderer_version`
(`dossier-r2`) changes whenever any output changes.

**What the session judge reads (`render/session_judge.rs`).** The loader reads a session record
(`store/persistence/dossier_view/record.rs`, three set-based queries bounded by the as-of moment):
every turn of the session in order, including turns a hook, a background notification, a wakeup or
a peer message opened; Claude Code's "the user stepped away" recap requests, which belong to no
turn; and the lessons supplied to the session, one per lesson, newest 20. Each turn carries its
prompt, the prompt kind from `turn_facts.prompt_kind`, its **stop text** (the text blocks of
`turn_facts.stop_request_id` only), the last non-empty text of the turn when the stop request wrote
none, how it stopped, and mike's own record of the work: files touched, tool counts, tool errors,
checks run and failed, and the `git commit` and `git push` commands it ran (counts, plus up to three
commands cut to 160 characters). When the stop request is a recap request, which is common because a
recap request is primary and falls inside the previous turn's request range, the turn's last real
text is used as its stop text. The text is `#n HH:MM <kind>`, `PROMPT`, `STOPPED WITH`, `DID` and a
`REACTION` line per turn, oldest first, then `RECAPS` (Claude's own account, which may be wrong),
`LESSONS SUPPLIED`, `PROMISES` and `DIRECTIVES`, each `(none)` when empty. Reactions, promises and
directives are always part of it. The default budget is 60,000 characters and a bundle's stored
`digest_budget_chars` below that is raised to it. Over budget, the oldest turns are shortened first
(prompt to 200 characters, `DID` to one line, stop text to its last 600 characters), then the oldest
lessons and recaps are dropped, then the oldest turns are merged into one line; the ending turn's
stop text is never dropped. `final_assistant_text` is unchanged and still read elsewhere.

**The as-of rule.** `Knowledge` mode, the default for every live reader and for REST and MCP,
admits a row only if mike had recorded it at or before T. `Reconstructed` mode, for evaluation
over history only, also admits capture-derived rows recorded later about events before T. The
judge never sees promises, live verdicts, steering facts, base rates, holdout labels or the
subject's own next genuine message. REST (`GET /api/sessions/{id}/dossier`) and MCP
(`get_session_dossier`) return every item whole and paged, beside the exact rendered text.

**Steerer sections.** A steerer's view is a list of named sections (`SteererSection`,
`dossier/view/types.rs`): `ending`, `reactions`, `directives`, `promises`, `steering_facts`,
`asks`, `corrections`, the three `similar_*` sections, `notes`, `opening` and `turns`. A caller that
wants a few of them loads only what those read with `Needs::for_sections`; an integration test
(`dossier_view/sections.rs`) holds every section's narrow load equal to the full one. A list
written newest first (`reactions`) is cut from its old end when it does not fit. Context a
steerer's judge needs about the session is added here as a section, never formatted beside
the dossier. [`docs/STEERING_EXTENSION.md`](STEERING_EXTENSION.md) says how.

### Decision: Diagnostic Reporting (not Injection)

**Problem**: The mitmproxy weasel-detector injected corrections into Claude's system prompt. This was:

- Visible to Claude (detectable, can be reasoned away)
- Unbounded growth (corrections accumulate)
- Post-hoc (fires on next request, not the one that violated)
- Fragile (stateful inter-hook coupling)

**Design**: Response analysis produces findings attached to the analyzed request and visible in the web UI. The analyzer registry runs on streaming and buffered completion paths. Analysis itself does not edit a prompt; the separately enabled `reminders` stage can reuse available prior-request diagnostics and deliver them by request append or Remote Control.

The **weasel intercept** (§4.5) separately suppresses a buffered response and issues a correction request. Diagnostic reporting, diagnostic-reminder delivery, and response replacement are distinct mechanisms with distinct gates.

This decision describes the analyzer's responsibility. It does not prohibit downstream consumers from turning a finding into a reminder, or imply that the wider proxy never injects.

### Decision: Separate Routers for the Proxy and the Inspection Plane

The Rust binary runs **three `axum::serve` futures sharing one `AppState`** (`crates/mike/src/serve/listeners.rs`, `serve/shutdown.rs`) — not one axum instance for everything. Each listener gets its own `Router`.

```
Proxy bind (127.0.0.1:9988) — NO Tower layers at all
  /v1/{*rest} ..... Proxy handler → api.anthropic.com
  /v2/{*rest} ..... same handler

Inspect bind (127.0.0.1:9989) — full browser-facing layer stack (§6)
  /api/* .......... REST API
  /api/ws ......... WebSocket for real-time events

SPA bind (127.0.0.1:9990) — the inspect router merged with the embedded SPA
  /api/*, /api/ws .. identical to the inspect bind
  everything else .. SvelteKit build, index.html fallback for client-side routing
```

The decision being preserved here is the *router split*, not the bind count: the proxy path must not inherit a layer added for the browser API. It gets no response compression, no `accept-encoding` negotiation, no content-type negotiation, no body logging — the response is teed through byte for byte. The inspect and SPA routers get the opposite. Because `spa_router` is literally `inspect_router(state).merge(spa_router())`, the browser API exists twice, but the proxy router is the one thing nothing merges into.

This is a structural property of the proxy router's empty stack, not a byte-identity guarantee on the request body: the mutating stages in §3 still run on `/v1/*` and can rewrite what is forwarded. All three binds share one `AppState` clone and one `CancellationToken`, so a single SIGINT shuts the whole process down cleanly.

**Origin allow-list, not permissive CORS.** The inspect router's `CorsLayer` is configured with `AllowOrigin::list(..)` from `ProxyConfig::spa_origins`, falling back to `http://127.0.0.1:9990` + `http://localhost:9990` when that is empty. Any browser page served from another origin is denied at preflight, which prevents CSRF against mutating routes while the operator has another tab open. `host_guard` extends the same idea to the `Host` header and to WebSocket upgrades (§6). Set `MIKE_SPA_ORIGINS` and `MIKE_INSPECT_ALLOWED_HOSTS` (both comma-separated) to widen either list. Neither is authentication — see [`SECURITY.md`](SECURITY.md).

**Filter rules are DB-only state.** Rules live in `rules.rules` and the in-memory `ArcSwap`. The create/patch handlers return `201/200` with `{"rule": {..}, "warnings": []}` (the `warnings` array is a stable wire shape, always empty today), and delete returns `204`.

**Why the SPA bind can be given away.** `spa_enabled` defaults to `true` and `mike` embeds `frontend/build/` via `rust-embed` ([`crates/mike/src/spa.rs`](../crates/mike/src/spa.rs)) — no separate process, no `vite preview` step. Frontend development is the exception: `scripts/start-proxy.sh` sets `MIKE_SPA_ENABLED=0` so an independent `vite dev` can take `127.0.0.1:9990`, serve the SPA from source with HMR, and HTTP-proxy `/api/*` and `/api/ws` to the inspect bind. Changing a Svelte component then needs neither a `cargo build` nor a frontend rebuild, and restarting the Rust binary does not drop the browser's WebSocket the way it drops Claude Code's in-flight stream. `scripts/deploy-proxy.sh` uses the same switch to yield the port back to an already-running `vite dev`.

### Decision: Start Monolithic, Split Later

Begin with a single crate. Extract into a workspace when:

- Compile times exceed 30s incremental
- We need a separate MCP server binary
- Clear library boundaries emerge from usage

Premature crate splitting creates coupling through public APIs before the design is stable.

The workspace today builds three binaries: `mike` (`crates/mike/` — proxy bind, inspect bind, SPA bind, capture pipeline, TUI, `mike spawn` launcher), `mike-mcp` (`crates/mike-mcp/` — MCP bridge), and `proxy-forward` (`crates/proxy-forward/` — the HTTPS MITM sidecar). The MCP bridge does not depend on the proxy crate — it talks HTTP to the inspect bind. The edge/inspect process split is tracked in [issue #156](https://github.com/temet-ai/mike-private/issues/156); response-table normalization (formerly "Phase 12") has already shipped.

## 9. Rust Code Architecture

### Organizing Code: Domain Modules, Not Layers

Rust doesn't have classes, services, or dependency injection. The pattern is **domain-oriented modules** with structs + impl blocks as the unit of behavior.

**No "services/", "repositories/", "controllers/" directories.** Organize by what the code does.

### Module Map (`crates/mike/src/`)

**This table is abridged and hand-maintained — it names the modules whose *purpose* is not obvious from their name, and it omits many that exist.** For the complete list, read the directory, or the `mod` declarations in `lib.rs`. Where this table and the source disagree, the source is right.

| Module | Purpose |
|---|---|
| `proxy/` | Core proxy domain. `handler.rs` is the thin axum entry point for `/v1/*` and `/v2/*`; `engine/` holds the actual pipeline (`request_pipeline.rs`, `mutation_stages.rs`, `guards.rs`, `capture_register.rs`, `finalize.rs`). `response/` splits streaming from buffered responses. `upstream.rs` handles reqwest forwarding and URI rewriting. `headers.rs` is pure header filtering/rewriting. `remote_control/` is the push channel into a live session. |
| `pipeline/` | The stage abstraction the mutating stages implement: `RequestStage`, `StageBody`, `StageContext`, and `STAGE_ORDER` — the declared order §3 lists. Each domain module contributes its own `stage.rs`. |
| `extract/` | Pure functions for request/response body inspection. `request/` extracts model, prompt, system, tools, params, session_id. `response.rs` extracts usage, stop_reason, text/thinking/tool deltas. `content.rs` has content block helpers. No async, no state, fully unit-testable. |
| `sse/` | SSE parsing and tee. `tee.rs` is the channel-based byte-tee. `parser/` is the eventsource-stream wrapper that emits `ProxyEvent`s. |
| `capture/` | The capture-path helpers the engine calls: request-id reservation and session admission at arrival, tool-result attachment, in-flight registration. |
| `store/` | In-memory request store. `mod.rs` is `RequestStore` (`Arc<RwLock<RequestStore>>`). `models/` holds `InterceptedRequest`, `RequestStatus`, `TokenUsage`, `ProxyEvent`. `reminders.rs` is the per-session pending-reminder queue (`enqueue_reminder`). `updater/` is the background event consumer that applies `StoreEvent`s. `persistence/` holds Postgres write paths and `rehydrate/` the read paths. `operator_turns/` manages the OPEN→CLOSED lifecycle. |
| `api/` | Inspect bind REST/WS. `manifest.rs` builds the router and declares each route's MCP coverage (tool, resource, or exempt); `manifest/` holds the per-domain route tables. `handlers/` holds per-resource REST handlers for `/api/*`. `ws.rs` broadcasts `ProxyEvent` to WebSocket subscribers. `host_guard.rs` is the Host/Origin allow-list middleware. |
| `launch/` | mike's own terminal launcher (§18). `backend/` is the `TerminalBackend` trait + registry; `herdr/`, `herdr_core/`, `tmux/`, `terminal/` are the adapters. `cli/` is the `mike spawn` verb implementations (`open`, `kill`, `list`, `doctor`, `warm`, `fork`, `templates`, `reap`). `request/` splits and assembles a launch's claude argv; `brief.rs` stages the prompt; `channel_link.rs` finds a launched session's transcript; `reap/` classifies and signals orphaned claude processes. |
| `spa.rs` | SPA bind router (embedded SPA bind, `:9990` by default when `spa_enabled`). Serves the built SvelteKit SPA (`frontend/build/`) via `rust-embed`, with an `index.html` fallback for client-side routing; compiled empty (`has_spa_build` cfg off) on a Rust-only checkout with no frontend build. |
| `filter/` | System-prompt filter pipeline. Applies drop/replace/append rules against `system[]` and `messages[*].content[]`. Zero-alloc fast path when rules list is empty or all disabled. `FilterConfig` is hot-swapped via `ArcSwap`. |
| `injected_replay/` | Keeps a full re-send byte-identical to the thread-continuation requests before it: records each block a stage appended to a user message, keyed by lane and a stable hash of that message, and splices it back wherever the message reappears. Each record is also written off the request path to `overrides.injected_replay_records` (per machine) and rows touched in the last hour are reloaded at startup, so a restart does not break the prompt cache. A lane is in use while it sends thread continuations or replays a block; every 10 minutes, and once at shutdown, a worker moves the rows of lanes in use forward, then deletes rows untouched for an hour and drops the same records from memory, so memory never replays a record the database has lost. |
| `lazy_sections/` | Trigger-conditional section strip + reminder re-injection (§4.2). Runs after the filter, before the recall injector. |
| `recall_injector/` | Detects `<mem:recall topic="X"/>` in replayed assistant text and injects matching `memory.lessons` rows as a `<system-reminder>` (§4.3). |
| `reminder_on_token/` | Strips (and, when enabled, resolves) the PUA-delimited resolver token a `PostToolUse:Bash` hook splices into the last user message; runs immediately after the filter, before `lazy_sections`. |
| `compose_prompt/` | Prompt composition pipeline. Runs after the filter pipeline. Only fires for `PrimaryFirst` turns (first composable per session); subsequent turns are `Passthrough`. Uses byte-splice (not parse-and-reserialize) to preserve cache keys and field order. `ComposerService` is backed by an `ArcSwap` composition cache. |
| `reminders/` | Appends `<system-reminder>` blocks: consolidated-lesson injection (`apply_session_lessons`) plus prior-request analyzer findings (`apply_reminders`). Fires before the upstream send. `workspace_briefing.rs` is the `workspace_briefing` stage: a roster and peer briefing appended on Primary/PrimaryFirst turns that are not tool loops, behind the `workspace_briefing` toggle. |
| `weasel_intercept/` | Streaming gate over an SSE reply (`gate.rs`, `frames.rs`, `stitch.rs`). Passes frames through as they arrive; cuts the reply at a listed phrase only, and stitches a second upstream answer onto the same message. |
| `resolvers/` | Intent resolvers — pre-computed answers served via `reminder_on_token` for hook-emitted grep/find/rg queries. |
| `resync/` | Local-DB-fallback resync engine (Architecture B): idempotent, FK-remapping replay that merges rows captured against the local fallback Postgres back into the remote DB once it's reachable again. |
| `read_dedup/` | Pipeline stage that collapses repeated file-read results in the replayed conversation. |
| `repeated_notices/` | Pipeline stage that keeps the first copy of each notice Claude Code adds to a pushed message, a channel message or a message the operator sends mid-turn, and removes later copies from the forwarded body. Default off. |
| `proxy_tools/` | The `mike_session_roster` definition and its answer (`catalogue`, `declare.rs`, `answer.rs`, `roster.rs`), served to tether through the `proxy-tools` routes. The proxy declares no tool and answers none from the stream. |
| `feature_toggles/` | DB-backed, hot-swappable overlay for the feature toggles, mirrored into an `ArcSwap` for the hot path. `TOGGLE_META` declares each toggle's scope and reactivity; `ResolvedToggles` is the per-session snapshot every pipeline stage reads. |
| `settings/` | Central settings registry (`SETTINGS_META`, assembled in `meta.rs` from the `meta_*.rs` files) for the tunable, non-boolean `/settings` parameters — the expanded operator-tunable `ProxyConfig` surface. |
| `memory_harvester/` | Parses `<mem:update topic="X">body</mem:update>` from accumulated assistant text at stream-end and writes each as a `memory.lessons` row with `source='harvester'`. Gated by the `harvester` toggle (default on — it reads the model's own output and writes locally; it changes no forwarded byte). A `kind` outside `correction`, `convention`, `warning`, `preference` is stored as `convention`. A session on the `(no project)` sentinel writes no lesson, because a lesson there reaches no session. Each reply that carried a tag adds a `memory.harvest_runs` row (tags found, lessons written, skipped, truncated) for the weekly learning audit. |
| `dossier/` | The dossier of per-turn facts. `genuine/` classifies every prompt (genuine operator message, machine event, probe, agent lineage) and resolves each turn's next genuine message as of any moment. `build/` derives a turn's facts (`resolve.rs`, `checks.rs`, `ended_on.rs`, `session_class.rs`) and orchestrates a batch (`mod.rs`, `load_step.rs`, `session_step.rs`, `assemble.rs`, `classify_step.rs`). `worker.rs` is the builder's own subscriber to `OperatorTurnClosed` with a backstop sweep, behind the `dossier_builder` toggle. |
| `steerer/` | Post-response evaluation fleet, default off. `mod.rs` + `fleet/` coordinate the fleet task. `config.rs` holds `SteererConfig` and the per-steerer sub-configs, all `enabled = false`. `refocus.rs` re-grounds drifting sessions. `verifier/` builds the verifier's judge input (ask ledger, session action list, tool-call summary, trajectory digest); `verdict.rs` holds `SteererVerdict`. `inject.rs` builds the interrupt-reminder framing for a fired steerer's message; `stage/` is the pipeline-side drain that actually delivers it, not a direct HTTP call. `gate.rs` is the shared stage-1 predicate helper. `registry.rs` tracks the debounce ledger per session. `verdict.rs` + `service.rs` wire the fleet evaluation loop. |
| `llm/` | `OpenRouterClient` — shared structured-output LLM client used by the steerer fleet and the judges. `openrouter/` wraps `verdict::<T>()` calls (structured JSON schema + response deserialization) and owns the retry policy. |
| `agents/` | Agent registry domain. `AgentSource` enum (Observed, FileBacked, Dynamic). `Agent` struct definition. `store.rs` re-exports `PatchAgentParams`. |
| `analysis/` | Diagnostic pattern analysis. 19 patterns across 5 categories; reporting only, never injected into responses. `EmbeddingService` for pgvector-backed `recall_similar_turns`. Correction labelling is done by the turn judge (`judge_worker/`, §8). |
| `config/` | `ProxyConfig` (serde) + figment 4-layer pipeline (defaults → config file → env → CLI). `load/` is the pipeline itself, `proxy_config_defaults.rs` the defaults, `app_state/` the `AppState` construction. `subcommands/` handles `print-config` and `migrate-check`. |
| `diagnostics/` | Process-level diagnostics wrapper around the `analysis/` analyzer framework; `rss.rs` reads max RSS. |
| `observability/` | Structured event emission (shed events, spans) — the tracing *subscriber* is set up in `serve/tracing_init.rs`. |
| `memory_cap/` | Global RSS cap manager. `Sheddable` trait + `ShedRegistry`. Background RSS tick loop. `capture_admission_throttled` atomic bool to shed new captures under memory pressure. |
| `in_flight.rs` | In-flight request registry. DashMap-backed with RAII `InFlightGuard`. Hard capacity bound (default 500) returns HTTP 503 + `Retry-After: 1` when saturated. |
| `seat_memory_worker.rs` | Keeps `memory.seat_memory_items` equal to what `memory.seat_memory(project)` returns for every project with seat launches, so knowledge search reads the seat tier through a GIN index. Gated by the `seat_memory_index` toggle (default off) and the `seat_memory_index` worker lease. Each 30 s tick reads the `seat_memory_sources` row of `memory.change_generations` (bumped once per statement inserting launches or fleet events; mail inserts no longer bump it, since a mail row reaches seat memory through the operator turn that consumes it, which the 30-minute backstop or the next bump picks up) and refreshes only when it moved, plus a 30-minute backstop; the sessions to recompute come from `memory.seat_sessions_touched`, and unchanged rows are not rewritten. Local only. |
| `machine_probe/` | The probe pass that keeps this machine's rows in `projects.machine_capabilities` current (temet-ai/mike#628, `crates/mike-features`): at boot, every 10 minutes and on failure nudges. Described under "Decision: Machine State Decides Where Work Runs". |
| `cache_breaks/` | Prompt-cache break scanner (`spawn_cache_break_scanner`, no toggle: it only reads captures and writes its own schema). Each 60 s tick reads main-thread responses (turn origin `primary`/`primary_first`, no agent id) past its cursor in `prompt_cache.scan_state`, settled for a minute, that wrote over 5k cache tokens (`candidates.sql`), and pairs each with the session's previous main request. `detect.rs` calls it a **break** when the previous request's cache TTL (1 h or 5 m, from its `usage.cache_creation`) had not run out and the read fell short of the previous cached prefix by at least 5k tokens and a fifth, and an **expiry** when the TTL had run out and the request went cold; a model change is never either. For a break, `load.rs` walks the thread link (`thread.previous_message_id` to `responses.upstream_message_id`) back to the last full send, and `attribute.rs` finds the first place the sent bytes differ from what that full send and the continuation deltas sent (tools, system, the message prefix, then each delta), ignoring `cache_control` and the billing header block. If the client's original bytes differ there too the cause is `client`; otherwise it is `mike`, and the stage is the one the transformation manifests of the sending request and this one applied (the filter when its reason code changed between them). Rows go to `prompt_cache.breaks`; a mike-caused break also logs a warning. The first pass starts seven days back; `POST /api/cache-breaks/rescan` moves the cursor back. Surfaced by the `prompt_cache` capability row (degraded when mike caused a break in 24 h, shown on the home page), `/diagnostics/prompt-cache`, the session page (`/api/sessions/{id}/cache-breaks`), and the Wright check `prompt_cache_breaks` (a stage with three breaks in 24 h). |
| `retention_worker.rs` | DB-side TTL sweep on a timer, gated by the `retention_sweep` toggle (default on). Deletes expired sessions and orphaned messages; no filesystem orphan sweep (bodies are BYTEA in Postgres). Replaces the removed `sweep.rs`. |
| `db_listener/` | Postgres LISTEN/NOTIFY on `proxy.row_changed` and `mike.config_changed`. Re-broadcasts each `proxy.row_changed` notification as `ProxyEvent::RowChanged` for the tables in `RowChangedTable` (§6). A `mike.config_changed` notification (statement triggers on `config.feature_toggles`, `config.settings` and `config.machine_settings`, migration `20261115060000_config_changed_notify.sql`; `steering.steerers` and `rules.rules`, migration `20261115080000_registry_config_changed.sql`) wakes `config_reload.rs`. After a 250 ms coalescing window it reloads both overlays, the steerer registry and the filter rules from the database, refolds the live `ProxyConfig` behind `state.config()` (`config/live.rs`), and pushes the in-flight cap, store budget, analyzer registry, composition switch and log level into the running process. It also reloads on every (re)connect, so a write made on another machine reaches this one within about a second, with no restart. Exponential backoff on errors (100 ms → 30 s). |
| `startup.rs` | Boot-time recovery and warm-up, called from `serve/startup_sequence.rs`: `run_startup_session_sweep` (only when `sweep_at_startup`), `run_mailbox_reload` (re-enqueue undelivered cross-session messages), `run_composable_session_warmup` (seed the composable-session index from the ledger). There is no config watcher — mike does not read a config file. |
| `wright/` | Wright, mike's resident engineer. `watch/` is the worker behind the `wright` toggle: every 5 minutes it loads the enabled rows of `wright.checks` due for the pass's cadence, and between passes it runs the checks a change concerns (below), runs each (`bounded.rs` runs a stored sql query in a READ ONLY transaction with the row's `params` bound as `$1` and a 10 s statement deadline; `logs.rs` reads `wright.log_lines` for a level, repeat count and window, across all machines, and groups by target and shape into one problem per message whatever the machine or source (evidence lists `sources` and `machines`); `logs_collect.rs` runs first in every regular pass on every machine, before the lease check, and stores that machine's ERROR and WARN lines of the last hour from the newest `mike.*.log` in `log_dir` (JSON, source `mike-json`), the sidecar log (`sidecar.log`, `.deploy/proxy-forward.log`, source `sidecar`, text format parsed by `logs_text.rs`) and the panic lines of the proxy's stdout (`proxy.log`, `.deploy/mike.log`, source `proxy-stdout`) into `wright.log_lines`, inserting only lines newer than the machine's newest stored line per source and deleting its rows older than two hours; `forks.rs` is the cold-fork Rust probe) and records the run, opening, recurring or healing the `wright.problems` it finds. No check definition or threshold is compiled: `definition.rs` validates names, params and queries, and the checks are listed, added, changed, disabled and removed while mike runs through `GET/POST /api/wright/checks`, `PATCH/DELETE /api/wright/checks/{name}` and the `wright_checks` MCP tool (a sql query is executed once before it is stored). Four checks ask whether work achieves anything, not only whether it fails or is slow (migration `20261120166500`): `idle_polls` (a statement run often by a mike role that changes or returns almost no rows per call, judged over its last 30 to 65 minutes from `wright.statement_counters`, which the runner fills before each `idle_polls` pass with at most two counter snapshots per statement, a new one once the newest is `min_window_minutes` old, so a statement never flagged is not judged over its whole history; migration `20261120166990`), `reads_outpace_writes` (a read-only statement run often that is read far more often than the tables it names in FROM and JOIN, through views and partitions, are written, rows returned or not, judged over the same window from `wright.statement_counters` and the table write counters the runner saves with each snapshot in `wright.table_counters`; migration `20261123100000`), `steering_work_without_reader` (steerer calls made after their steerer was disabled or deleted, and acceptance-criteria writer calls made while no verifier is enabled) and `stale_launches` (open launches the launch reaper should have closed, §18). `repeated_messages` (migration `20261124170000`) reports a predecessor rule whose requests store again messages their session already stored. `stale_launches` replaced `orphan_launches` and its remedy `close_orphan_launches`, which saw only launches whose registration had been reaped and closed them quietly, hiding 75 launches left open since September. A check reports a problem only while it still happens: `slow_queries` and `idle_polls` leave a statement unflagged, so its problem heals, when nothing has called it since its evidence (and never reopen a closed problem from evidence that has not changed), and `steering_work_without_reader` and `wright_engineer_runs` report only when the last wasted call or failed run was recent (`recent_minutes`; migrations `20261120166950`, `20261120166960`, `20261120166965`). **Waking on a change (temet-ai/mike#781).** A check's `params.wakes` names the changes that run it: `request_error`, `machine`, `link`, `dependency`, `role`, `settings` (an `event` check with no list wakes on `request_error`). `notices.rs` waits for a row in `requests.errors`, written by any machine and announced as `request_errors` on the change feed, and for a change of `MikeState`. `mike_state/signals.rs` compares two states by the facts a check can depend on and leaves out heartbeats, notices, spend, limiter windows, boot ids and builds. `wakes.rs` runs a failed request's checks after 30 s. It holds any other change for 60 s and drops it when it has gone back. While Wright is off, or another machine holds the role, changes move the baseline and nothing is kept. `params.subject` (`role` or `machine`) says a check can be narrowed: the runner binds the role or machine that changed as `$1->'subjects'`, writes it to `check_runs.subject`, and closes only problems of that subject. When a whole run of such a check fails, the same pass runs it for each subject alone, so one machine's bad data does not hold back another's result. An `event` check leaves the five-minute pass while it is healthy, its last whole run is under an hour old and the change feed runs; the hourly run finds a missed change. |
| `wright/remedies/` | Wright's known fixes (temet-ai/mike#74). A worker spawned at start whatever the `wright` toggle says: it polls every 15 s, does nothing while the toggle is off, and under the `wright_remedies` worker lease runs a pass after each new watch run (and at least every 5 minutes). A pass takes over actions left `claimed` or `applied` by a crash (it raises `wright.actions.fence`, and every later write names the fence, so a runner that lost the action stops and records nothing; a setting that the change log shows was already changed for this action is not written again), claims each open episode that has an enabled, unpaused `wright.remedies` row and no `wright.actions` row (`UNIQUE (remedy, episode_id)`, claimed under a row lock that enforces `daily_limit`), reads the prior state, acts through the owner (launch close: `LaunchDb::record_launch_closed`; sender notices: `LaunchDb::tell_senders_not_delivered`; settings: `SettingsService::set_for_machine_with_source` with a change-log source; filter rules: `FilterService::update`), and verifies by reading the resource again. A seat of a running fleet is never touched: the coordinator gets one templated notice through `LaunchDb::insert_message` instead. A refusal or failed verify counts toward a streak; three pause the remedy with the reason. After `measure_after_passes` complete runs of its check an action whose episode is still open is `ineffective`; three in a row turn the remedy off with the reason. Sessions in `wright.wright_session_uuids()` (Wright's own) are never acted on or measured. Setting and filter rule changes have an undo that compares the stored effect, and for settings the change log, with the current state and records `undo_conflict` when they differ. API: `GET /api/wright/remedies`, `PATCH /api/wright/remedies/{name}` (operator switch and limits, recorded in `wright.remedy_changes`), `GET /api/wright/actions`, `POST /api/wright/actions/{id}/undo` (409 on conflict). |
| `wright/investigate/` | Wright's engineer (temet-ai/mike#73). The `wright_engineer` worker is spawned at start whatever the toggle says, idles while `wright` is off, and each minute under its lease reconciles runs that did not record their end, then picks the representative problem of the first cause in `wright.cause_queue` order (pinned causes first, then `rank_priority`; see `wright/triage.rs`) that has no enabled remedy, no finding on any open episode of its problems, no live follow-up, fewer than two attempts across its problems and no failed attempt in the last 30 minutes, doubling (`cause_queue.retry_at`) (a run the Claude API refused, its `stdout.log` result carrying `api_error_status`, ends `unavailable`, is no attempt, and no engineer run of any mode, investigate, repair or answer, starts again until the reset its captured 429 names in `anthropic-ratelimit-unified-reset`; without that header it waits 10 minutes, doubling with each refusal in a row up to 6 hours: `sql/engineer/api_backoff.sql`, `StartRefused::Limited`). A run is `claude -p` inside `bwrap` (`sandbox.rs`): every namespace unshared including the network, `--die-with-parent`, `--clearenv` then only the run's variables, read-only `/usr`, `/etc`, the claude, mike and mike-mcp binaries and the slot worktree `.claude/worktrees/wright` (detached at `origin/main`, refreshed before a run, every `.env*` masked with `/dev/null`), a tmpfs home holding only the `claudeAiOauth` part of the Claude credentials and a generated `settings.json` and MCP config, and one writable directory, the run's `out/` under `~/.local/state/mike/wright/runs/<id>/`. Inside, `mike wright sandbox-relay` listens on 127.0.0.1:9988 and :9989 and carries every connection to one bind-mounted unix socket; outside, `relay.rs` serves that socket for the run and forwards only `POST /v1/messages` and `/v1/messages/count_tokens` to the proxy and `GET /api/*` to the inspect API, never `/api/wright*`, `/api/settings*`, `/api/config*` or `/api/ws`, strips credentials from inspect requests and adds `x-mike-wright-run`; everything else is 403. Limits live in `wright.engineer_limits` (daily starts, wall seconds, tool calls, tokens; `GET/PATCH /api/wright/engineer-limits`) and are counted from captured traffic for the run's session every 15 s; a breach, the deadline, the toggle turning off or shutdown kills the whole process tree, and a run is not started, and a running one is paused (SIGSTOP), while the 1-minute load passes the processor count or the deploy lock is held (paused time moves the run's `deadline_at` forward each poll, so only running time counts against `wall_seconds`; a run paused two hours in all is killed). `wright.investigations` holds one live row at most (partial unique index), written `starting` with the starting mike pid before the spawn. A run loads the user and project setting sources: the worktree's `AGENTS.md`, and the machine checkout's `.claude/agents/`, `.claude/rules/` and `.claude/skills/` (private, never in git) bound read-only as the run's user-level directories. It runs as a repo agent (`investigate/specialist.rs`): investigate, compare and answer runs as `wright-engineer`, a repair as the agent that owns its part (`rust-developer`, `db-dev`, `scripts-developer`, `frontend-developer`, `release-tooling-developer`, `docs-writer`, `user-guide-writer`). The brief is built from typed fields only; the episode evidence goes to `in/evidence.json` as data, with the open problems of the same cause, the machines the problem is about and the machine the run is on. **Continuing a cause (temet-ai/mike#781).** `in/cause_thread.json` (`investigate/thread.rs`, read by `sql/triage/thread.sql`, at most 16,000 characters) is the accepted record of the cause: its last finding, the ten oldest open questions in full, what was ruled out, repairs and how they ended, its live follow-ups in its own words, news since the last finding, earlier findings and attempts without one. More open questions go to `in/open_questions_<n>.json`, 16,000 characters each, and none is dropped. Nothing of another cause is in the request. The record is read through the cause each problem belongs to now, so merging or separating causes moves it. An accepted finding can continue the Claude conversation it came from (`investigate/conversation_file.rs`): the run's file is moved to `wright/threads/<finding>.jsonl` beside the run folders and named in `wright.provider_threads`, and the next investigation of the cause forks a copy of it. It starts from the record alone when the file is on another machine, has changed, is over 120,000 tokens or 55 minutes old, when causes were merged or separated since, when the purpose or the Claude Code program differs, or when Claude no longer finds it; then the same run is launched again without it. `out/finding.json` can ask questions, answer open ones by id and list what was ruled out. One transaction ends the run while its row is live and stores the finding, questions, answers and follow-ups, or none of them (`accept.rs`). Output a live run wrote that was refused is kept in `investigations.refused_output` for the next attempt, marked as not accepted; the output and conversation of a run that was killed or lost its row are thrown away. **Comparing** (`investigate/compare.rs`): after a finding is accepted, a short run of its own (`RunMode::Compare`) is given the finding, the other waiting causes and the check's other live follow-ups, and answers which causes it explains and which of its unfiled follow-ups repeat an older one; they are merged in one transaction. It runs only when there is something to compare, is tried twice, and its conversation is deleted. `investigations` records the boot, input size, list-price cost and the finding a run continued. `out/finding.json` is validated (a confirmed cause names an owning part that exists in the slot, or the finding says the cause was not established; evidence is never empty) and stored in `wright.findings`; `GET /api/wright/investigations`, `/api/wright/findings` and `/api/wright/findings/{id}` read them. `wright_session_uuids()` lists Wright's own sessions so measures can leave them out. |
| `wright/triage.rs` | Wright's triage, run at the end of every watch pass. Each open problem without a cause is assigned to a `wright.causes` row: by `check_name` and its resource with numbers and hashes replaced by `N` (first 60 characters), or, for a check whose `params.group_by` is `run` (`decisions_health`, `prompt_cache_breaks`), by the check run that opened its episode, so one run that flags many resources at once is one cause. The view `wright.cause_queue` ranks causes with an open problem by `problems + ln(1 + observations) + days open + impact + ln(1 + amount)` (`priority`), where an observation is a pass that brought new evidence for an open episode, not every pass that reported it again; the operator can pin a cause (`wright.causes.pinned_at`) and replace its score (`operator_priority`), and every reader (the page list, the engineer's pick, the overdue mail, the recurrence comments) orders by `pinned DESC, rank_priority DESC, cause_id`, where `rank_priority = COALESCE(operator_priority, priority)`. A pin does not make the engineer take a cause that has a finding, a live follow-up, a known fix or no attempts left. A cause with a finding on any open episode, or a live follow-up, is known and is not investigated again. The run that compares an accepted finding may list `same_cause_as` (ids of other waiting causes, only for an established cause); those causes are merged into the finding problem's cause (`merged_into`, problems moved), and later problems with a merged cause's key land in the root cause. When a known cause's problems are seen again after its follow-up's issue was filed, the follow-up worker comments the new occurrences on that issue at most once a day (`followups/recurring.rs`, `commented_at`) instead of filing another. A cause with no finding, follow-up or remedy that has waited over 6 hours is mailed to the operator's newest live non-fleet session once a day (`notified_at`). Every merge writes one `wright.cause_merges` row per absorbed cause (`by` is `engineer` or `operator`, with the problem ids moved), and the operator can merge causes by hand and separate an operator merge again. Named groups (`wright.cause_groups`, `wright.causes.group_id`) only change how the page shows causes. `GET /api/wright/causes` lists the queue with the operator's state, the merged causes, the groups and why the engineer will not take a cause; the operator-token routes `PATCH /api/wright/causes/{id}`, `POST /api/wright/causes/{id}/merge`, `POST /api/wright/cause-merges/{id}/separate` and `POST`, `PATCH`, `DELETE` on `/api/wright/cause-groups` change it, and `GET /api/wright/causes/{id}/problems` lists a cause's open problems. |
| `wright/repair/` | Wright's code repair (temet-ai/mike#75). The worker is spawned whatever the `wright` toggle says, idles while it is off and ticks every 2 minutes on every machine whose mike runs from a checkout (no machine lease). Only the fix host, the machine named by `wright.followup_limits.fix_host` (default `omit`, set through `PATCH /api/wright/followup-limits`), commits fixes; other machines still investigate. Every fix of a UTC day, from repair runs and from issue fixers, is committed on one branch `wright/fixes` (one `wright.fix_batches` row per day, branched from a fresh `origin/main` by `worktree.rs` `open_batch`). Every day's batch uses the same branch name in the same worktree, `.claude/worktrees/wright-fixes`, so its `target/` build output carries over from day to day; a batch that lands leaves that worktree detached at `origin/main` and deletes its branches here and on `origin` (the remote copy only while it is still at the batch's commit), a batch that is held (`refused`, `failed`) renames its branches to `wright/held-<batch id>[-n]` so the next batch starts `wright/fixes` from main instead of on the held fixes, and today's batch waits to open while an earlier batch in that worktree is still `closed` or `gating`. A batch row from before the shared worktree keeps its dated folder `wright-fixes-YYYY-MM-DD`, which is removed when its batch ends. A fix host tick first closes every open batch of an earlier day (`batch.rs`; a batch with no fix is ended without a gate, and closing waits while a fixer is live or a repair is editing), lands each closed batch, then keeps today's batch and claims one finding of kind `code_defect` with its cause established and an owning part (one `wright.repairs` row per finding, and the unique index `wright_repairs_one_live_per_problem` keeps one live repair per problem), unless a fixer is live. The engineer run (`port.rs` `RepairEngineer`, implemented over the engineer run in `engineer.rs`) edits the day's worktree. The executor uses no model: it resets the tree, refuses (`policy.rs`, judged against the batch head before this fix, so only the fix's own files count) changes to Wright's code, migrations or toggles, authentication, gate, hook and lint configuration, credentials, deploy paths, binaries and patches over 20 files or 600 lines, commits the patch as Wright with a `Wright-Repair: <id>` trailer, runs at most one check for the crates it touched (`check.rs`): the project's `build` command from `projects.project_checks` (set with `mike project checks`), read from the project state on each attempt, run through `sh -c` with `{packages}` expanded to `-p <crate>` per crate; a project with no build command refuses the repair with the reason `project has no build command; set it with mike project checks` (#645). It then ends the repair as `batched`; a refused or failing fix is taken off the branch again. After the day ends `batch_land.rs` rebases the branch onto `origin/main` (a fix that conflicts is dropped with `git rebase --skip`, recorded `dropped` and rebuilt by a new repair, up to three attempts; a run that finds the defect already fixed names the commit in `repair.json` `already_fixed`, which the executor checks is on main (`already_fixed.rs`)), pushes it (there are no git hooks, so nothing checks the branch on the way), opens one pull request titled `fix: Wright's fixes for YYYY-MM-DD` listing every repair and `Fixes #n` for every issue fix, and merges with `gh pr merge --squash --match-head-commit`; when `origin/main` moved after the push it closes that pull request, rebases onto a new branch `wright/fixes-<n>` (the first `<n>` free here and on `origin`, so a branch another batch left on the remote is passed over) and pushes again (never a force-push, at most 3 pushes). A restart while the batch is `gating` leaves it so and the next tick starts again from the rebase, first recording a merged pull request as landed. A branch whose push fails is `failed` and the operator is mailed (`batch_mail.rs`). Batch states: `open`, `closed`, `gating`, `refused`, `landed`, `failed`; read through `GET /api/wright/fix-batches`, and `POST /api/wright/fix-batches/{id}/land` (operator token) closes a batch so the next tick lands it. Every git and gh step goes through `runner.rs` `CommandRunner`. Wright's own code is repairable like any other part; the policy (`repair/policy.rs`) refuses only the feature toggles (the operator's switch that turns Wright off), authentication, credentials, deploy paths and the gate's own configuration. The checks `wright_engineer_runs`, `wright_repairs` and `wright_followups` open problems on Wright's own faults, so they reach the engineer and repair like any other. States: `editing`, `prepared`, `batched` (committed on the day's branch, waiting for the batch), `dropped` (taken out of the batch, with its reason), `gate_failed`, `refused`, `landed` (the batch's merge sha), `deployed` (the running binary's build commit contains the merge), `healthy` (the problem stayed healed for 24 hours after `deployed` and its check ran again), `ineffective` (the problem came back or never healed after `deployed`; its cause is investigated again); `gating` stays in the list for old rows. An ended attempt keeps its reason and leaves the day's worktree as the previous fix left it, and other worktrees are never touched. At start, this machine's interrupted repairs are settled without repeating a step: a repair in `editing` or `prepared` becomes `refused` or `gate_failed` with `interrupted` set, and only its own edits or commit are reset off the day's worktree (`git reset --hard` to the head before it, never removing the worktree), while `batched` fixes stay; a batch left `gating` is gated again on the next tick. Wright never deploys. Read through `GET /api/wright/repairs?problem_id=&limit=&before=` and `GET /api/wright/repairs/{id}`. |
| `wright/conversation/` | The operator's conversation with Wright (temet-ai/mike#76). `mike serve` writes `$XDG_STATE_HOME/mike/operator-token` (mode 0600, 32 random bytes in hex) when it is missing, and `mike wright pair [--open]` prints `http://localhost:9990/wright#pair=<token>`. `POST /api/wright/messages` and `POST /api/wright/steers/{id}/undo` need `Authorization: Bearer <token>`, compared in constant time; a sender field, `Host` or `Origin` grants nothing. A post stores one `wright.messages` row per `client_msg_id` and one `wright.reply_jobs` row. The conversation worker is spawned always and does nothing while the `wright` toggle is off. It runs a pass when a reply job is created (the post handler's local wake, or a `proxy.row_changed` NOTIFY on `wright.reply_jobs` INSERT for a post through another machine's inspect API), when the next queued job's `not_before` or a running job's lease falls due, and on a 10-minute backstop (§9, "Workers Wait on the Change Feed"); steers and decision notices run in every pass, so they follow an answer at once. A pass claims a due job under a 90 s lease it renews every 30 s, so a job whose process died is claimed again after a restart (`wright.reply_jobs.fence` goes up with each claim, every write names it, and a worker whose renewal finds another claim stops its run), and the answer, its links and any steer are stored in one statement keyed by the job, so a job is answered once. An answer comes from one engineer run (`engineer.rs`, `RunMode::Answer`; until #73 lands it answers that the run is not available). A proposed steer is parsed against the closed set in `steer.rs` (`pause_remedy`, `resume_remedy`, `open_problem`, `set_engineer_limit`, `skip_problem`, and the triage-queue kinds `pin_cause`, `unpin_cause`, `set_cause_priority`, `merge_causes`, `separate_merge`, `group_causes`, `ungroup_causes`, parsed in `steer_causes.rs` and applied by `cause_steers*.rs` through the same store methods as the `/api/wright/causes` routes); anything else or out of range is stored as refused with the reason. The reply brief (`job.rs`) names every kind, and `in/evidence.json` carries the problems the operator named in full with the record of their causes (`cause_threads`), the other open problems in short, and `causes` (short rows with everything a queue steer needs) and `groups` so the model can resolve a cause by id, check name or resource text. `steer_apply.rs` applies a steer through the owner's code and records `prior` and `effect` in `wright.steers`; an undo checks `version` and that the resource still matches `effect`, and answers 409 otherwise. An answer's links are kept only when the row exists; the kinds are `problem`, `episode`, `action`, `finding`, `repair` and `followup`, and each problem in the answer's evidence carries its follow-ups (at most 5: id, kind, state, title, issue number and url, fixer session and machine), so Wright says what is filed for a problem and who is fixing it. When an answer sets `needs_decision`, `conversation/notice.rs` selects the newest live, leased, unreleased non-fleet session with role `wright` (`sql/conversation/operator_session.sql`, #415), not an arbitrary operator session. Without one the decision remains on `/wright` and is not claimed for mail. `claim_notices.sql` marks notices before mailbox insertion, so an enqueue failure is not guaranteed a retry; mailbox insertion also does not prove display or reading. The same recipient query is used for held-batch notices (`repair/batch_mail.rs`, an attempt when held, no separate retry queue) and causes waiting over six hours (`triage.rs`; eligible reminders are claimed before enqueue and rate-limited to once per 24 hours). Inspect `/wright` rather than treating absent mail as an empty queue. |
| `wright/followups/` | Wright's follow-up register (temet-ai/mike#269). Engineer findings list follow-ups (`check_tuning`, `code_defect`, `hardening`, `root_cause`); `wright.followups` keeps one live row per kind, check and owning part, so a second finding on the same thing is added to the open row through `wright.followup_findings` instead of opening another. A remedy verified `recurrence_actions` or more times in `recurrence_days` days whose check still opens problems becomes a `root_cause` follow-up that the engineer investigates. The follow-up worker (lease `wright_followups`) files each `open` follow-up as a GitHub issue in `wright.followup_limits.repo`, labelled `wright` and carrying a `wright-followup:<id>` marker so it is never filed twice (at most `daily_filed` a day), and hands each `filed` one to a fixer session with `mike spawn open` in the day's batch worktree on a quiet machine, only the fix host's entry of `fixers` (over ssh for a remote host; at most `daily_handoffs` a day, one fixer in all). It starts no fixer while a repair is `editing` or `prepared`, or when there is no open batch for today. The fixer does not make a worktree or branch, push or open a pull request: it commits its own paths on `wright/fixes` with `Fixes #<n>` and `Wright-Followup: <id>` and ends. It follows the fixer: issue closed or its pull request merged is `fixed`; a session that ended and left a commit with its trailer on the batch branch (found with `git log` on the fix host's worktree, over ssh when remote) marks the follow-up `batched` without counting a failed attempt, and the day's pull request closes the issue through `Fixes #<n>`; a session that ended without a commit returns the follow-up to `filed`, and after `max_attempts` tries it is `stuck`. States: `open`, `filed`, `handed_off`, `batched`, `fixed`, `dropped`, `stuck`. Read through `GET /api/wright/followups?state=&limit=&before=` (default 50, at most 200; `{followups, next_before}`) and `GET /api/wright/followup-limits`; `PATCH /api/wright/followup-limits` needs the operator Bearer token. The sandbox relay refuses all `/api/wright*` routes, so an engineer run cannot reach them. |
| `metrics/` | Prometheus metrics registry and handle, exposed at `GET /api/metrics`. |
| `serve/` | Server lifecycle: `listeners.rs` binds all three listeners and builds their routers, `workers.rs` spawns every background worker, `startup_sequence.rs` orders boot, `tracing_init.rs` installs the tracing subscriber and OTel layer, `shutdown.rs` owns the graceful-shutdown deadlines (§11). |
| `tui/` (in `crates/mike-setup`) | Terminal UI, what a bare `mike` on a TTY starts instead of the server. `mike-setup` also holds `setup/`, `doctor/`, `service/`, `claude_code/`, `stack/`, `db_provision/`, `user_config/` and `uninstall/`; it asks the binary what only the binary knows (the embedded web UI, the scheduled jobs, the lesson-relations default) through `host::Host`, which `crates/mike/src/setup_host.rs` implements. |
| `app.rs` | Router assembly: `proxy_router` (two routes, no layers), `inspect_router`, `spa_router` (the inspect router merged with the embedded SPA). |
| `error.rs` | `ProxyError`, `SseError` — all domain error types. |
| `types.rs` | Shared value types: `RequestParams`, `TurnType`, `TurnOrigin`, etc. |
| `main.rs` | CLI parse and subcommand dispatch only. It answers the version and hook fast paths, then routes to `serve`, `tui`, `claude`, `spawn`, `config` or the corpus export. Tracing setup lives in `serve/tracing_init.rs`, not here. |

### AppState: The Dependency Root

One `AppState` struct holds everything. Handlers extract it via axum's `State<AppState>`. The definitive field list is `crates/mike-features/src/state/mod.rs`; what follows is the **shape**, grouped by role, not a transcript — the struct has grown well past what is worth mirroring here, and a mirrored copy is the thing that goes stale first.

| Group | Fields |
|---|---|
| Core capture | `store` (`Arc<RwLock<RequestStore>>`), `client` (shared reqwest client), `event_tx` (`broadcast::Sender<ProxyEvent>` feeding WS + the store updater) |
| Lifecycle | `config` (`Arc<ProxyConfig>`, immutable after startup), `shutdown` (`CancellationToken`), `tracker` (`TaskTracker`) |
| Persistence | `persist: Option<PersistHandle>` (None when `persist_enabled=false`), `retention`, `resync_status` |
| Counters / telemetry | `request_count`, `last_request_at_unix`, `started_at`, `metrics_handle` |
| Hot-swappable (`ArcSwap`) | `analyzer_registry`, `filter_config`, `steerer_registry`, `in_force` (toggles and settings as one versioned `InForce` snapshot), plus `composer` and `lesson_cache` which wrap their own swaps |
| Services (`Option<Arc<S>>`, None without persistence) | `filter_service`, `steerer_service`, `feature_toggle_service`, `settings_service` |
| Per-session caches | `session_toggle_cache`, `channel_link_attempted`, `injection_gate` |
| LLM | `embedding_service`, `judge_llm`, `llm_usage_sink`, `steerer_openrouter_key`, `model_catalogue`, `openrouter_usage_cache` |
| Capacity | `in_flight`, `shed_registry`, `capture_admission_throttled` |
| Remote control | `remote_control_streams` |

**Where a request id comes from.** `RequestId::next()` (`store/models/request_id.rs`) hands out a process-local `AtomicU64` value, but that value is **provisional**. `run_request_pipeline` uses it to tag early events, then `capture::insert_stub_and_mint_id` reserves a real id from `requests.requests_id_seq` (`PersistHandle::reserve_request_id`, blocks of 64 ids per `nextval`) and replaces it with `RequestId::from_raw(outcome.id)` — the bigint the identity sequence assigned. The row itself is INSERTed later, at completion. Everything downstream (the in-flight registry, the snapshot, the WS frames, every inspect URL) uses that DB-assigned id. The process-local counter survives only as the fallback when persistence is disabled, where there is no database to ask.

Dependencies flow one direction: `main.rs` → `serve` → `AppState` → handlers/tasks. For tests: construct `AppState` with a wiremock server URL and test configuration.

### Error Handling: Three Layers

```
Layer 1: Domain errors (thiserror)     → ProxyError, SseError
Layer 2: Handler errors (IntoResponse) → map domain errors to HTTP responses
Layer 3: Application errors (anyhow)   → main.rs startup, CLI, config
```

For upstream error responses (429, 529, etc.): **forward verbatim** — don't wrap in ProxyError.

### Request Pipeline

The real stage order, its three execution phases, and where the composer and the request-arrival step sit in it are in §3 — that is the single description, and this section deliberately does not restate it. Two points belong here rather than there:

- The proxy handler is **not** Tower middleware and the proxy router carries no layers, so nothing added for `/api/*` can wrap the forward path (§8, "Decision: Separate Routers for the Proxy and the Inspection Plane").
- `turn_origin` is promoted from `Primary` to `PrimaryFirst` when `store.is_first_composable_request_in_session(&session_id)` returns true — that promotion is what gates the composer.

### SSE Tee

`tee_sse_response()` in `sse/tee.rs`:

```
Upstream body stream (reqwest Bytes chunks)
        |
        +──── body_tx (mpsc 32-slot) ──────────────► client (Body::from_stream)
        |
        +──── parser_tx (mpsc 64-slot) ────────────► parser task
                                                       (eventsource-stream,
                                                        emits ProxyEvent stream)
```

Critical design decisions:

- **`send().await` on parser channel, not `try_send()`** — backpressure is intentional; the 64-slot buffer absorbs bursts.
- **Raw bytes to client** — never reserialize; preserves SSE comments/keepalives.
- **`Bytes::clone()` is O(1)** — Arc refcount bump, no data copy.
- **Client disconnect** — `body_tx.send()` fails → generator exits → `parser_tx` dropped → parser finishes.
- If `parser_rx` is dropped (parser task panicked): continues forwarding to client only.

### Weasel Intercept Module

`weasel_intercept/` implements the **buffer-then-decide** pattern described in §4.5.

```
upstream bytes stream
        │
        ▼
 ┌─────────────────┐     parser_tx (Bytes clone, O(1))
 │  gated          │────────────────────────────────►  parser task (capture)
 │  forwarder      │
 │  SseFramer      │   frame ─► StreamGate::admit
 │  StreamGate     │              Forward(frames) ─► body_tx ─► client
 └─────────────────┘              Cut { word, kept }
        │
        ▼ on a cut
   close the client's open block ─► second upstream request
   ─► stitch its frames onto the same message ─► body_tx ─► client
```

`WeaselInterceptConfig` fields: `enabled` (default false), `forbidden_words: Vec<String>`, `correction_prompt: String`.

**On `Cut::Word`**:

1. The gate hands over the reply's full text, the text before the phrase (`kept`), and a `text_delta` frame carrying the held part of `kept`; the forwarder sends that frame, then closes the open block.
2. `CorrectionRequest::build_body()` splices the original request body + an assistant turn holding `kept` with trailing whitespace trimmed + the correction prompt, which asks the model to continue from the cut.
3. A provisional `RequestId` is allocated for the correction request.
4. A minimal `InterceptedRequest` is inserted into the in-memory store for the correction.
5. `RequestStore::insert_request_stub_to_db()` reserves the correction's id (no row is written yet); that id supersedes the provisional one.
6. The original request is marked `intercepted=true` + `correction_request_id` (bigint FK → `requests(id)`) in the store at once and in the DB via `mark_intercepted`, which waits for the original's row.
7. The correction request is sent upstream; its response is teed through its own parser+store_updater pair, and `stitch::Stitcher` renumbers its frames onto the message the client already has, dropping the continuation's leading whitespace when `kept` ended in whitespace.

### Single-Write Request Capture

**Arrival**: `capture_request_stub` / `insert_request_stub_to_db` (`store/request_stub.rs`) reserve the request id, hold the row in the row gate and admit the session; no request row is written. The request lives in the `RequestStore`, with its stream blocks, tool uses and dispatches, until it completes. See the complete lifecycle in §8 and [`REQUEST_FLOW.md`](REQUEST_FLOW.md).

**Completion**: `snapshot_terminal` (`store/terminal_snapshot.rs`) calls `capture_retry::record` → `PersistHandle::record_request`, one transaction that INSERTs the request row with every column final and writes the dependent rows, the response row, diagnostics and the turn rows. It removes the live entry only after the write succeeds, then backfills agent instances.

**Aborts and crashes**: `close_aborted_request_in_db` writes an aborted request once with the `error` status. There is no `Pending` row and no boot-time recovery sweep; a hard crash loses the requests that were in flight. The decision record under §5 gives the full account.

### Agent Instances Lifecycle

**`AgentSource` enum**: `Observed` (detected from tool_use in traffic), `FileBacked` (from `~/.claude/agents/` definitions), `Dynamic` (runtime-created by agent orchestration).

**Auto-capture on tool_use**: tool uses and agent dispatches are held on the in-flight request and written inside `record_request` with the request row. After that write, terminal primary capture invokes `create_instances_for_dispatches` to link those dispatches to instances (`store/terminal_snapshot.rs`).

**`agent_instance_id` population** — two steps:

- **At capture** (`store/persistence/agent_instance_capture.rs`): every `subagent` and `workflow_subagent` request gets `agent_instance_id` when it is written. The instance is, in order: the linked predecessor's instance when the request continues a thread; else the instance whose first request has the same session, `claude_code_agent_id` and turn origin; else an unclaimed instance for the persona (`first_request_id IS NULL`); else a new instance created with this request as `first_request_id`, linked at once to the session's unclaimed Agent dispatch whose `worker_producer_id` equals the request's `claude_code_agent_id` when that dispatch's result has already arrived.
- **After the orchestrator turn** (`create_instances_for_dispatches`, `dispatch_instances/create_for_session.sql`): each undispatched `subagent` instance is linked to the Agent dispatch whose `worker_producer_id` (the `agentId` in the Agent tool result) equals the `claude_code_agent_id` of the instance's first request, read from the view `agents.instance_dispatch_pairs` (#636). Nothing is paired by order, and no instance is inserted for a dispatch whose worker has not sent a request. The orchestrator request itself never becomes a subagent instance.

**`agents.instances` table**: one instance per sub-agent run. `dispatch_id` is nullable: NULL until the worker's agent id is matched to a dispatch, and always NULL for `workflow_subagent`, which has no Agent dispatch.

**A worker request's operator turn** (#637, `turn_lifecycle/inheritance/`): a `subagent` or `workflow_subagent` request, and any other request that carries a `claude_code_agent_id` (the side calls Claude Code makes for a running agent: `agent_label_sidecar`, and the agent's own `web_fetch_sidecar`), takes the turn of the request that started its agent, through `memory.request_dispatch_parents`, climbing through agents dispatched by agents. For an agent an Agent call started that is the call's request (its instance's dispatch, or the dispatch whose `worker_producer_id` equals its `claude_code_agent_id`). For an agent a `Workflow` script started, which no Agent call names, it is the session's first request with a `Workflow` call and the same `claude_code_prompt_id`: Claude Code sends the launching prompt's id on every request of such an agent for as long as it runs. While that dispatch's result has not arrived, a request with an agent id keeps `operator_turn_id` NULL rather than take the turn open at its time; when the result arrives, `reconcile_dispatch_results` stamps the agent's waiting requests and those of agents it dispatched, and refreshes the turn's counts. Only a worker request with no agent id takes the turn open at its time; one whose agent neither link names keeps no turn. Only parents in the request's own session count: a session started with `spawn_session` has every request linked to the spawning call in the other session, and that link neither gives a turn nor makes the agent's own dispatch link ambiguous. Linked back to `requests` via `requests.agent_instance_id` (BIGINT).

**Predecessor at capture**: `capture_request_stub` (`store/request_stub.rs`) parses the body's `thread` (`ThreadLink::from_body`, `store/models/thread_link.rs`) and resolves the predecessor at arrival, before the request id is reserved (`store/thread_links.rs`); the predecessor is stored with the row at completion: the in-memory request whose response carried `previous_message_id`, else `responses.responses.upstream_message_id` (`idx_responses_upstream_message_id`). `messages/predecessor.rs` then picks the rule, stored as `requests.predecessor_rule_id`: `thread_link` (a continue with a resolved link; every delta row is `added`, none `removed`), `thread_start` (`create` opening a lane, or with fewer than three messages: no predecessor), `thread_restart` (`create` with three or more messages in a lane that already has a request, which is Claude Code's full re-send after an idle gap: the predecessor is the lane's latest request, `messages/chain_bridge.rs` walks its `thread_link` chain back to the last start or restart so every message body already stored is reused through `carry_forward`, and only messages new to the conversation get `added` rows; no `removed` rows), `lane_fallback` (no thread, a continue that did not resolve, or an unknown thread type: the latest earlier request in the lane, scoped to the agent instance for `subagent`/`workflow_subagent` and never a main-thread predecessor for a subagent without an instance), `none`. Claude Code's agent progress-label calls (one user message opening `<task>` and asking to "Describe the agent's most recent action") carry the subagent's agent id but are side calls: turn origin `agent_label_sidecar`, no instance, no predecessor.

**Correcting rows from before the thread link** (#354, `messages/delta_correction.rs`, spawned from `serve/workers.rs`): requests with no `predecessor_rule_id` are walked in id order, 500 per batch with a 2 s pause, under `pg_try_advisory_xact_lock` so one proxy of those sharing the database runs it. Each batch is one statement: a continue whose `previous_message_id` resolves takes that request as predecessor (`thread_link`); creates become `thread_start`/`thread_restart`; the rest `lane_fallback` or `none`. Removed rows on linked continues, creates and agent label calls are deleted, their added rows re-pointed. Progress is in `requests.delta_correction_state` and the `thread_delta_correction` row of `/api/capabilities`; space returns after `mike reclaim-space`. The `thread_protocol` row reads the last hour's main and subagent requests (cached 5 minutes, `cache_breaks/thread_protocol.rs`) and goes degraded when a thread type is unknown, over 2% of continues name an uncaptured response, tool loops arrive without a thread, label calls are captured as subagent turns, or the linked share falls below half the day's.

### Event-Driven State Updates

```rust
pub(crate) enum ProxyEvent {
    ModelConfirmed { id, model },
    UpstreamMessageIdReceived { id, upstream_message_id },
    StreamingStarted { id },
    TextDelta { id, text },
    ThinkingDelta { id, thinking },
    ToolUseStart { id, tool_id, tool_name },
    ToolInputDelta { id, partial_json },
    ToolUseEnd { id },
    ResponseComplete { id, stop_reason, usage },
    ResponseError { id, error },
    UsageReceived { id, input_tokens, output_tokens },
    DiagnosticReady { id },
    RowChanged { table, row_id },  // from Postgres LISTEN/NOTIFY
    MemoryShed { bytes_freed },
    MemoryTick { used_bytes },
}
```

A background `store/updater.rs` task subscribes to `StoreEvent`s (derived from parser output) and applies them to `RequestStore`. `ProxyEvent`s are broadcast to WebSocket subscribers and any other listeners.

### Workers Wait on the Change Feed

A worker with nothing to do sleeps until a table it reads changes; it does not ask the database on a timer. On 2026-11-22 idle sweeps were the largest share of mike's background database time (the fleet loops alone ran about 15 statements a minute, the mail outbox about 5,500 sweeps an hour, with no fleet live and no Codex session bound), and Wright's `idle_polls` check reports any statement that runs often and returns almost nothing.

**Mechanism.** `ChangeFeed` (`crates/mike-base/src/change_feed/mod.rs`) counts the `proxy.row_changed` notifications `db_listener/` receives, per `RowChangedTable` and, for session-scoped tables, per session. A worker reads `generation()` before its pass and then awaits `wait_for_change(tables, since, backstop)`, which returns when one of its tables moved past `since`, when the listener resynced (a reconnect counts as a change of every table), or when the backstop passes. Reading the generation before the pass means a change made during the pass wakes the worker at once. `is_fed()` is true only while the change-feed pump is alive and the config listener is connected (`mike_state::feed`, `mike_state::listener`); otherwise, including at startup before the listener connects and while it backs off, every worker keeps its fixed interval. Two memos on `PersistHandle` keep a reader's query away: `fresh_ticket` / `mark_fresh` / `is_fresh` (`store/persistence/fresh_marks.rs`) record that a read found nothing new at a generation, and `feed_memo.rs` keeps memos: per recipient for the mailbox, the turn-guard steerer row (`guard_steerer`, until `steerers` moves), and per session for the dossier builder's prompt-classification check (`turn_facts/classify_memo.rs`: a session found fully classified under this binary's `CLASSIFIER_VERSION` is not asked again until its `requests` generation moves, so a rebuild of an idle session by the backstop or a judge costs no statement). A change on another machine reaches this one through the same NOTIFY, so a worker's wake does not depend on where the write happened.

| Worker | Waits for | Keeps its interval while | Backstop |
|---|---|---|---|
| Fleet display (20 s), brief refresh (30 s), retrospective (20 s) (`mike-fleet/src/launch/fleet/idle.rs`) | `launch.fleets` or `launch.launches` change (`launch_fleets`, `launch_launches`) | its tick found a live fleet, a pending retrospective or an open rule audit | 600 s |
| Both judge workers (an active rejudge run); cross-session worker (guard thresholds in force; the newest calibration rollup and its rates) | `rejudge_runs`; `guard_thresholds`; `eval_rollups` | nothing: each skips its query until its table changes. A run queued in this process drops its mark at once | none |
| Lesson consolidation (`mike-lessons/src/lesson_worker/consolidation_worker.rs`, projects with raw lessons and, at night, with daily ones) | after a claim that took nothing: a `lessons` change (an insert, delete, or a change of stage, `embedded_at`, project, source or text revision, or of a shape finding), or the earliest time at which a project can be claimed without one: a lesson turning old enough, a due time, a refused lesson's retry, 30 s while another machine holds the project, or the next nightly hour (`project_work/next_due.sql`) | a pass of its own ended, or the idle or nightly-hour setting changed | that time; the loop looks every 30 s |
| Lesson cache (`mike-lessons/src/lesson_worker/cache_worker.rs`) | a `lessons` change | nothing | 30 s |
| Wright conversation worker (`wright/conversation/worker.rs`) | `wright_reply_jobs` INSERT (a post through another machine's inspect API), the local wake of the post handler, or the next due time of a queued job's `not_before` or a running job's lease (`next_due.sql`) | a job waits that this machine cannot take (no engine, lease elsewhere), or after a failed pass (5 s) | 600 s |
| Conditions worker (`mike-fleet/src/conditions/worker.rs`) | an armed condition: the earliest `not_before` or retry time (`next_armed.sql`); with none armed, a registration (`POST /api/conditions` signals in process, since a condition belongs to the machine whose mike created it) | a condition is due: it then watches requests, sessions, mail and fleets as before | 600 s with none armed |
| Code-findings poster (`mike-fleet/src/change_record/code_scan/post.rs`) | a scan on this machine recorded a change, a change still waits for its session's name, or `code_findings` was turned back on | replies run at the settle cadence from a delivery that carried a request id until a minute after the last one, and once at start for deliveries left by the previous process | none |
| Mail outbox (`mike-launch/src/mail_outbox/worker.rs`) | with no Codex thread bound, a `runtime_threads` INSERT (migration `20261120166900`, so a binding made on any machine wakes it); bound and idle, a `mailbox_messages` or binding change | mail is open: 5 s | 120 s when idle and bound |
| Wright repair follow (`wright/repair/follow.rs`, every machine's repair worker) | a `wright_repairs` state change (migration `20261120166992`) or a `wright_problems` state or `healthy_at` change (migration `20261120167900`), so a deployed repair is marked healthy when its problem heals | this tick attempted or landed one | 600 s while a repair is landed (its merge waits for the running build) or deployed |
| Wright watch (`wright/watch/mod.rs`, checks with a `wakes` list) | a `request_errors` INSERT (30 s later) or a change of `MikeState`'s machines, links, dependencies, roles or settings version that holds for 60 s | the five-minute pass for every other check | 1 hour for `event` checks, 5 minutes without the change feed |
| Wright remedies (`wright/remedies/mod.rs`, 15 s tick) | a `wright_check_runs` INSERT (migration `20261120167900`) in place of reading `max(id)` of `wright.check_runs` | no change feed runs: it reads `max(id)` each tick | 5 minutes |
| Lesson worker, vector repair (`mike-lessons/src/lesson_worker/vector_repair.rs`: accepted lessons with no vector or one from another embedder) | after a pass from the start of the list that found nothing: a `lessons` change (an insert, delete, or a change of stage, `embedded_at`, project, source or text revision) or a different current embedder | the last pass found rows, or no change feed runs: every 30 s tick | 3600 s (a later `expires_at` or a dropped supersedes relation does not notify) |
| Quiescence worker, due wakes with the turn guard off (`mike-features/src/quiescence_worker/due_wakes.rs`, `disable_all_pending_wakes`) | an `interventions` change (every insert, delete and changed update notifies) after a pass, so a pending wake written on any machine is disabled on the next 60 s tick | nothing: the update is sent only after an intervention changed or the feed resynced | none |
| Semantic worker, directive, anchor-carry and correction-tagging steps (`mike-knowledge/src/semantic/worker.rs`, `source_steps.rs`) | after a pass that found nothing: for directives a `dossier_directives` INSERT (migration `20261120167200`, a directive entry written on any machine); for anchors a `semantic_anchors` INSERT (migration `20261120167210`, an anchor imported or carried on any machine); for the tagger a `correction_qualifications` notice (migration `20261120167500`: a `corrected` reaction label, or a live projected `corrected` verdict, on any machine) or turn items written by this worker's own build step in the same tick; for all three a different current embedder key | the last pass found rows (more may wait past the batch of 64), the tagger had no floor in force, or no change feed runs: every tick (300 s) | 3600 s |
| Session vector sweep and project centroids (`mike-knowledge/src/embed_worker/vector_gate.rs`, every 300 s on each machine) | the candidate read (`list_sessions_needing_embedding`), after a pass that found no session owing a vector: a `session_embedding_sources` notice (migration `20261120167510`: a session's chunk mark inserted or advanced, or its `overview_generated_at` changed, on any machine); the project-centroid refresh, after it ran: a `session_embeddings` change, or a vector written by this pass | the last pass found sessions (more may wait past the batch of 64), or no change feed runs | 3600 s |
| Change-record supervisor (`mike-fleet/src/change_record/watch/supervisor.rs`, `working.rs`; reads `checkouts_with_working_sessions`) | a `requests` notice naming a session that was not in its last answer (a session starting, or coming back after 30 quiet minutes, on any machine); a `checkout_edits` notice (migration `20261123120000`: an Edit, Write, MultiEdit or NotebookEdit call on an absolute path, so a folder edited outside the session's own one joins); a `locations` notice; a `session_projects` change generation (a session's project or location changed); a listener resync; or the window deadline: 30 minutes and 1 s after the oldest newest request among the roots it watches on this machine, when that root drops out. A `requests` notice also reads the Bash calls since the last read (`shell_commands_since.sql`, at most once a second): a folder they `cd` into, pass to `git -C` or set a variable to joins for 30 minutes (`shell_folders.rs`). Otherwise a `requests` notice of a session already in the answer only moves a newest request, which the deadline read picks up, and a `sessions` notice (it also fires on every status change) is not watched | no change feed runs: it reads every 30 s, as before | none; the `change_record` toggle is checked every 30 s in memory |

The mailbox has two more memos instead of a loop. The channel claim (each session's `mike-mcp` asks every 2 s) and the dead-letter revive after every captured request remember per recipient that they found nothing, with the `honour_held` flag the claim ran under, until that recipient's mailbox generation moves. For that to be sound every transition that makes a message claimable has to notify, so the `mailbox.messages` update trigger also fires when a hold is lifted (`held_until_turn` true to false, `release_held_mail`) or a claim is released (`claimed_at` set to NULL, `unclaim_message`; migration `20261120166100`); setting `claimed_at` stays silent because it only makes a message less claimable. A session's inbox and outbox lists (`GET /api/sessions/{id}/messages`, which the mike, mike-mail and fleet-comms mods poll, and the reply-link candidates) are kept per session in a `session_mail_memo.rs` memo until that session's mailbox generation moves, so the lists are read only when its mail changes. The recipient's last request and last eligible turn are read only for messages still awaiting delivery (no `sent_at`, `channel_delivered_at`, `consumed_at` or `dead_lettered_at`), the only rows whose `delivery_state` they decide; other rows carry `null` for both, as the `get_session_messages` tool says. Each recipient's pair is kept in a `recipient_activity.rs` memo until a `requests` change notice names that recipient, and a send's `fetch_recipient_activity` uses the same memo. Before, both reads ran on every answer, about 1,080 an hour each across the five machines (2026-11-23); mail is delivered in a median 0.7 s (p90 11 s), so a poll rarely finds any undelivered. For that, a mailbox change notice also names the sender (migration `20261120167800`), so a delivery or consumption of mail a session sent moves the sender's generation too. A machine's checkout locations are kept in a `location_memo.rs` memo, keyed by machine, until a `locations` notice (migration `20261123120000`: a location added or removed, its project, machine, root, origin, parent or `created_at` changed, its `present_at` turning NULL or set, or a project's merge target or uuid changed); `checkout_rows`, `locations_on_machine` and `machine_location_roots` all answer from it, so the knowledge scan's two to three reads a 120 s tick (about 288 an hour across the machines on 2026-11-23) and folder placement's read per placing request cost no query while nothing moved. The scan still looks at every checkout on disk each tick. Its presence refresh rewrites `present_at` at most every 10 minutes and sends nothing, so a kept row's `present_at` can be old; when a kept row shows a main checkout missing from disk, `watch_checkouts` reads the rows fresh before it judges an automatic move. Three more writers stay quiet without a feed table of their own: the knowledge scan writes locations and sources only when they change (presence aside: `record_checkout_marks`, `set_location_origin` and the parent classification each update a row only when its value differs); a Remote Control heartbeat asks about its lease only when the lease it last saw (`renew_workspace_lease` records each expiry in a `PersistHandle` memo) is under 10 minutes from running out, and the statement returns the current expiry even when it renews nothing, so a value made stale by another machine costs one call and corrects itself; and the workspace reaper reads its candidate registrations in one statement per 120 s tick (a process that dies sends no change notice, so that tick is the work). Four reads keep their answer in a `feed_memo.rs` memo while the feed is fed (`fed_feed()`), so an unchanged answer costs no query: a session's goal row (`get_session_goal`, read by the fleet steerer's anchor on every prompt and response, the workspace briefing and `GET /api/sessions/{id}/goal`; about 264 reads an hour across the machines before), until a `session_goals` notice names that session (migration `20261123110000`: its goal, next steps, role, display name or instructions changed, its goal row was inserted or deleted, or the session was deleted), and at once after this process's own `set_session_goal` or a registration that wrote identity; a session's empty open-questions list in the change record's standing answer, until a `workspace_questions` change names that session as recipient (about 1,800 reads an hour before); the empty live-handoff list the follow-ups and repair workers check every minute, until a `wright_followups` state change; and `list_fleets_in_states`, keyed by the set of states, until a `launch_fleets` change. The change-generation reads (`thread_card_sources`, `thread_cards`, `seat_memory_sources`, `lessons` and `session_projects` in `memory.change_generations`, read every few seconds by the memory keeper, seat memory, lesson and knowledge workers) keep their value through `PersistHandle::kept_generation` (`generation_memo.rs`) until a `change_generations` notice (migration `20261120167900`); the injectable lessons mark is also read again once its earliest future `expires_at` passes. A `change_generations` notice names its row, so `kept_while_named_generations_hold` keeps a value until one of the named rows moves: the lesson worker's topic-withheld lesson ids (`lessons`, `skill_installs`, `agents`) and agent alias map (`agents`), read on every 30 s tick before (600 an hour each across the machines).

### Message Send Path

`POST /api/sessions/{id}/message` (`crates/mike/src/api/handlers/mailbox_post/`) answers once the send is accepted. The handler runs only what can refuse a send, all reads: the address, the input, a closed fleet seat and an ended recipient. A per-process writer (`writer.rs`) then does the rest in order: the insert and its commit, the fleet wake check, the Remote Control push and the delivery reads. The handler waits up to 100 ms for the writer's answer; past that it answers 201 with the minted `message_uuid` and a predicted `delivery_state` (`channel` when the recipient's channel listens, else `awaiting_eligible_turn`) and the writer finishes alone. A database error is retried three times (1, 2, 4 s); a send that still fails, or is refused after it was accepted, is logged at error level. Queued sends are written out before shutdown completes, but a message accepted and not yet written is lost if mike dies. The wake check runs after the insert: the writer inserts the message held when the check could hold it, then asks the model; a `wake` answer releases that one message (`release_held_message`) and pushes it; in shadow mode the message is inserted unheld and the answer is only recorded. An unthreaded reply is queued first; a spawned task then asks `mail_reply_link` which earlier message it answers and, when it names a parent, attaches the reply to that parent's thread (creating it if needed) with `in_reply_to` set (`attach_reply`), so the envelope the recipient sees first carries no thread for these replies. Only reads that could show the message wait for a pending send: `GET /api/sessions/{id}/messages...`, `GET /api/sessions/{id}/threads` and `GET /api/threads/{uuid}`, for at most 2 s (`read_wait.rs`), and only while a send to or from that session, or into that thread, has not been inserted yet; health, metrics and every other request never wait. Measured on 2026-11-22, a send's p50 went from 0.55 s to 11 ms.

### Body Extraction Module (`extract/`)

All pure functions — no async, no state, fully unit-testable. Operates on `serde_json::Value`. Never panic on missing fields — return Option/default.

**Request extraction**: extract_model, extract_stream, extract_system_prompt, extract_last_user_message, extract_message_count, derive_session_id, detect_tool_loop, extract_tool_names, extract_params

**Response extraction**: extract_usage_from_message_start, extract_usage_from_message_delta, extract_stop_reason, extract_text_delta, extract_thinking_delta, extract_tool_use_start, extract_input_json_delta

**Content helpers**: extract_text_from_content, has_content_block_type

### mike-mcp Crate (`crates/mike-mcp/`)

A separate binary using `rmcp 3.1`, spawned by Claude Code via `~/.claude.json`. Talks HTTP to the inspect bind (`:9989`). Tools are registered in [`crates/mike-mcp/src/tools.rs`](../crates/mike-mcp/src/tools.rs); run `mike-mcp list-tools` for the authoritative catalogue and count rather than trusting anything hardcoded here — it drifts. The bridge serves a lean **`core`** profile by default (the investigation surface + the memory/filter-rule/composition-read steering loop + workspace coordination) and the full catalogue one flag away (`--full` / `MIKE_MCP_PROFILE=full`). Coverage integrity (declared tools exist; no orphan tools) is enforced by `crates/mike/src/api/manifest.rs` + `crates/mike-mcp/tests/manifest_coverage.rs`.

The per-tool tables live in [`MCP_BRIDGE.md`](MCP_BRIDGE.md), which is reconciled against `list-tools` output — this document deliberately does not duplicate them (an earlier copy here accumulated four tool names that no longer existed).

`resources.rs` lists three MCP resources — `proxy://status`, `proxy://requests`, `proxy://sessions` — as synthetic indices over the same data, and additionally resolves the unlisted `proxy://requests/{id}` and `proxy://sessions/{id}` prefixes for a single row.

### Visibility Rules

- Default to `pub(crate)` — nothing is `pub` unless consumed by another workspace crate
- Never `pub` struct fields — use constructor + accessor methods
- `main.rs` calls `lib.rs` functions; `lib.rs` re-exports what `main.rs` needs
- Test helpers in `tests/common/`, never in `src/`

## 10. Storage & Retention

### Full Body Storage

Capture retains complete logical content rather than truncating inspection text. Original inbound bytes are kept at ingress and initially stored in `requests.requests.request_body`. Compaction may replace that inline copy with an envelope plus normalized messages/tools; `reconstruct::rehydrate_body` then returns `reconstructed: true`, and message serialization need not match the original bytes. The forwarded (sent) body is stored as content at capture: `requests.requests.sent_envelope` when it differs outside `messages`, `requests.sent_messages` rows for the messages that differ (all of them, with `sent_message_count`, when the count changed); `sent_content::fetch_sent_body` rebuilds it from those and the original's parts, never from `request_body`. Rows captured before that keep legacy `filtered_request_body` or byte patches (`sent_patch_*`), which `mike backfill-sent-content` converts while `request_body` exists; `mike compact-request-bodies` clears a body only when the original and sent versions rebuilt without it equal, as JSON, the versions derived from it. SSE capture stores assembled `responses.stream_blocks` and produces a JSON message body in `responses.responses.response_body`, not a verbatim SSE frame archive. `stream_blocks_gapped` exposes missing block capture. Non-streaming responses retain their buffered body. Retention and in-flight admission are controlled by:

- `default_ttl` (default `"365d"`) — per-entry TTL; overridable per-session and per-project
- `max_store_bytes` — total in-memory store cap; the RSS manager enforces this
- `max_in_flight` (default 500) — concurrent request cap; 503 when saturated

### Commit durability

Every pool connection runs with `synchronous_commit = off` (`store/persistence/pool.rs`): a commit returns once its WAL is written, and the WAL writer flushes it within a fraction of a second. A Postgres or OS crash can lose that last fraction of a second of capture and bookkeeping writes; it cannot corrupt the database. Migrations keep durable commits on their own connection. A burst of mailbox sends had waited only on `WALWrite` and `WalSync`, the commit fsync, with no lock waits.

### Pruning: Two Sweeps, One Optional

There are two entry points into the same `PersistHandle::sweep_expired_sessions` SQL, and only one of them is on by default.

**The periodic sweep** is the retention authority. `crates/mike/src/retention_worker.rs` spawns a timer that runs the session sweep and an orphaned-message sweep on each tick. Its toggle, `retention_sweep`, defaults **on**: a capture proxy that never forgets fills the disk, and honouring a TTL an operator configured is the opposite of a surprise.

**The startup sweep** is opt-in. `startup::run_startup_session_sweep` runs the same SQL once per process start, before binding the listeners, but only when `sweep_at_startup` is `true` — and it defaults **false**. That default is recorded as a deliberate operator exception, not an oversight: a boot-time bulk delete is the least recoverable moment to discover a TTL was set wrong.

Either way the SQL drops sessions where `last_seen < NOW() - ttl`. The pin/TTL cascade is `session.pinned OR project.pinned` → exempt from eviction; `session.ttl_override → project.ttl_override → default_ttl` → effective TTL. Requests, system-prompt observations, diagnostics and operator turns cascade off the session row. No filesystem orphan sweep is needed — bodies are in Postgres BYTEA columns.

An earlier continuous-loop sweep (timer-driven, `sweep_interval=60s`) was retired on 2026-05-28 after producing 30s MVCC lock cascades against concurrent request-row UPDATEs; the current worker is its replacement, not a revival.

### Eviction: Memory-Pressure Shedding

`memory_cap/mod.rs` runs an RSS tick loop. When RSS exceeds the configured cap:

1. `capture_admission_throttled` is set to `true` — new captures are shed at ingress
2. `ShedRegistry` walks registered `Sheddable` implementations in priority order and calls `shed(target_bytes)` until RSS is back under the cap

### InterceptedRequest (live-capture shape)

```rust
pub(crate) struct InterceptedRequest {
    // Identity
    id: RequestId,
    upstream_request_id: Option<String>,   // Anthropic's req_... from response
    upstream_message_id: Option<String>,   // Anthropic's msg_... from response
    session_id: String,                    // unified grouping key — always a canonical UUID (header-less requests are not captured)

    // Request metadata (extracted by extract::request)
    method: String, path: String,
    request_headers: Vec<(String, String)>, // masked, serializable
    request_body: Option<Bytes>,
    model: Option<String>, is_streaming: bool,
    message_count: usize, is_tool_loop: bool,
    last_user_message: String,
    tool_names: Vec<String>, params: RequestParams,
    project: Option<String>,
    human_prompt: String,
    turn_type: String, turn_origin: String,
    subagent_persona: Option<String>,

    // Response state
    status: RequestStatus,
    response_status: Option<u16>,
    response_headers: Option<Vec<(String, String)>>,
    response_body: Option<Bytes>,

    // SSE response accumulators (streaming only; written to DB at snapshot)
    tool_calls: Vec<ToolCall>,
    tool_results: Vec<ToolResult>,           // results matched against this request's tool_calls
    tool_results_in_body: Vec<ToolResult>,   // tool_result blocks carried IN this request's body
    token_usage: Option<TokenUsage>,
    stop_reason: Option<String>,

    // Timestamps
    created_at: DateTime<Utc>,
    completed_at: Option<DateTime<Utc>>,

    // Phase 3: diagnostics
    diagnostics: Vec<Diagnostic>,

    // Filter pipeline
    filter_applied: bool,
    filtered_request_body: Option<Bytes>,

    // System prompt observation
    system_prompt: SystemPromptObservation,

    // Weasel intercept
    intercepted: bool,
    correction_request_id: Option<u64>,

    // Agent attribution
    agent_instance_id: Option<i64>,
}
```

Headers stored as `Vec<(String, String)>` not `HeaderMap` — HeaderMap doesn't implement Serialize. Sensitive headers masked at ingress (`sk-***{last4}`).

**Tool fields are transient capture state, not the storage shape.** `tool_calls`, `tool_results`, and `tool_results_in_body` exist on `InterceptedRequest` only as the in-flight vehicles between extraction and the snapshot transaction. On settle, the snapshot tx writes them to the normalised `tools.uses`, `tools.results`, and `agents.dispatches` tables — there are no `tool_calls` / `tool_results` JSONB columns on the requests row post-cutover. Reads come back through the read-side aggregate views, never by re-walking JSONB blobs.

## 11. Observability

### OTel + Jaeger Integration

The proxy emits OpenTelemetry spans over OTLP/gRPC when `MIKE_OTEL_ENDPOINT` is set. Any OTel collector works; a common local setup is Jaeger all-in-one (OTLP on `:4317-4318`, UI on `:16686`).

Configuration:

- `--otel-endpoint` / `MIKE_OTEL_ENDPOINT` — OTel exporter URL; when unset, OTel is disabled entirely (no separate enable/disable flag)
- Console logging always on, OTel is opt-in via the endpoint being set

### Span Design

Two request spans, both at `INFO`, so every log line inside them carries their fields and OTel exports one trace per request:

- `proxy_request` ([`proxy/handler.rs`](../crates/mike-features/src/proxy/handler.rs)): `method`, `path`, then `session_id` once the request is accepted and `request_id` once the pipeline has stored it.
- `inspect_request` ([`api/request_span.rs`](../crates/mike/src/api/request_span.rs)), made by the inspect router's `TraceLayer`: `method`, `path`, `request_id` from `x-request-id`.

Tasks a request starts (SSE tee and parser, store updater, attribution and push stamps, Remote Control capture, weasel follow-ups) spawn through `spawn_tracked` / `spawn_detached` in `observability/spans.rs`, which carry the request span into the task. Long-running workers have no span: OTel exports a span only when it closes, and the module path already names the worker. API keys logged as `sk-***{last4}` only.

### Log levels and fields

- `error`: mike failed at its core job: forwarding, capture, startup. `warn`: a feature degraded and mike carried on; when the operator should know, it is also reported through `/api/capabilities` or `/api/health`. `info`: lifecycle. `debug`: expected fallbacks and routine decisions.
- Values go in fields, not the message: errors as `error = %e`, sessions as `session_id`. `scripts/lint-rust-log-fields` rejects the drifting names (`%err`, `err =`, `session_uuid =`, `%session`).
- Explicit `target:` names such as `mike::operator_notice` are stable filter names other docs refer to; everything else uses the module path.

### Prometheus

`GET /api/metrics` on the inspect bind exposes the standard Prometheus exposition. Built around `metrics`/`metrics-exporter-prometheus`. Three background gauges feed: `proxy_store_size` (every 2s), `db_pool_size` + `db_pool_idle` (every 2s), full memory ticker (every 5s).

### Shutdown

On SIGTERM/SIGINT (`crates/mike/src/serve/shutdown.rs`): stop accepting connections → broadcast `CancellationToken` → each of the three binds' `with_graceful_shutdown` gives in-flight connections a further 3s to finish → the joined-binds future is raced against `GRACEFUL_DRAIN_SECS = 10`, timed from the cancel signal, force-proceeding if connections (e.g. a long SSE stream) have not drained by then → `TaskTracker.wait` → flush OTel spans. A separate `SHUTDOWN_HARD_DEADLINE_SECS = 60` backstop task force-exits the process if the whole sequence wedges. See [`STARTUP_FLOW.md`](STARTUP_FLOW.md) for the exact source anchors.

## 12. Architecture Gap Fixes

### Timeout Matrix

| Timeout              | Value | Rationale                         |
| -------------------- | ----- | --------------------------------- |
| Connect              | 10s   | Fast fail on unreachable upstream |
| Read (streaming)     | None  | Opus runs 10+ min                 |
| Read (non-streaming) | 5min  | count_tokens can be slow          |
| Pool idle            | 90s   | Match upstream TCP keepalive      |
| Shutdown grace       | 3s per bind, then a 10s drain race, then a 60s hard deadline | Let in-flight complete without wedging the process — see §11 |

### Non-Streaming Response Path

For responses without `content-type: text/event-stream`: read full body, store, forward. The same request-mutation pipeline (§4) and identity-by-default posture apply as on the streaming path.

### Session Grouping

`extract::request::derive_session_id(headers) -> Option<String>` produces the grouping key. The proxy never invents a session identity — there are exactly two outcomes:

1. **`Some(uuid)`** — the `x-claude-code-session-id` header, when present and canonically well-formed (8-4-4-4-12 hex), returned verbatim. This is the authoritative Claude Code session id and the only value that is ever captured.
2. **`None`** — whenever a valid session UUID is absent (header missing, non-UTF-8, empty, or malformed). The request is still forwarded upstream byte-for-byte, but it is **not captured**: there is no honest `sessions.session_id` (a `uuid` column) for header-less traffic, and the proxy refuses to fabricate one. Real Claude Code always sends a UUID, so `None` only ever applies to non-Claude / probe traffic the inspection plane has no reason to record. `InterceptedRequest.session_id` (a non-optional `String`) therefore only exists on the capture path, after the `None` requests have been forwarded away.

`RequestStore` carries a `session_index: HashMap<String, VecDeque<RequestId>>` that holds ONLY ids — all summary fields (models, last_path, last_status, counts, timestamps) are computed live from `entries` on every read. Eviction drops the bucket entirely when its last member leaves. `list_sessions` / `get_session` readers on `RequestStore` back the `/api/sessions` + `/api/sessions/{id}` REST surface; the frontend `sessions.svelte.ts` store and `/sessions/[id]` SPA routes render them.

## 13. Web UI Architecture

The SPA's exhaustive route map, component inventory, store inventory, WS event catalogue, and TypeScript type list live in [`ROUTES.md`](frontend/ROUTES.md). This section keeps only the architectural shape.

### Frontend: Svelte SPA at Workspace Root

```
mike/                        # repo root
  frontend/                  # Svelte SPA
    package.json
    vite.config.ts           # SvelteKit 3 config (adapter-static) + dev/preview proxy /api/* + /api/ws → :9989
    src/
      app.css
      lib/
        api.ts               # REST client for /api/* (relative paths)
        api/memory.ts        # Memory-diagnostics REST helper
        ws.svelte.ts         # WebSocket for /api/ws (window.location.host)
        types.ts             # TypeScript types mirroring Rust DTOs
        context-keys.ts      # Symbol() keys for setContext/getContext
        components/          # Top-level + shell/, live/, message-view/,
                             # prompts/, filter/, help/, ui/ (shadcn-svelte)
        stores/              # *.svelte.ts — Svelte 5 runes stores
        state/               # liveSystem / memory state modules
        help/                # Glossary + guide content registry
        components/__storybook-stubs__/  # Stubs that sanitise stores for stories
      routes/
        +layout.svelte       # Single root layout — shell chrome + context providers
        +layout.ts           # ssr = false, prerender = false (SPA fallback)
        +page.svelte         # `/` — SystemLivePanel + onboarding card
        sessions/[sessionId]/+page.svelte                       # SessionOverview + timeline snippet
        sessions/[sessionId]/requests/[requestId]/+page.svelte  # RequestDetailColumn
        prompts/                                                # Composition + anomalies surface
        agents/                                                 # Agent registry
        analysis/                                               # Findings dashboard
        help/                                                   # Help landing + guides + glossary
        diagnostics/memory/                                     # Memory diagnostics page
    build/                   # Output of `pnpm run build` — embedded into the mike binary via rust-embed when present
```

Plain Svelte SPA, no SSR. **By default `mike` serves it itself on `:9990`** — `spa_enabled` defaults to `true`, and the build output under `frontend/build/` is embedded into the binary via `rust-embed` ([`crates/mike/src/spa.rs`](../crates/mike/src/spa.rs)). No separate process, no `vite preview` step. For frontend work, `start-proxy.sh` sets `MIKE_SPA_ENABLED=0` and runs `pnpm run start` (aliased to `vite dev`) on the same port instead, so edits under `frontend/src/` land in the browser with no rebuild.

### Shell Layout and Navigation

The root layout (`routes/+layout.svelte`) is the sole owner of the UI shell. It mounts:

1. **`TopBar`** — 44px top chrome: endpoint display + forwarding target, LIVE / PAUSED indicator, pause / refresh buttons, filter / help / palette triggers.
2. **`ConnectionBanner`** — WS reconnect / lagged-frame state.
3. **`.app` grid** — `DestinationNav` (left rail, grouped destination side-nav, ~260px collapsible) + a `{@render children()}` slot for the active route's content.
4. **Slide-in drawers** — `HelpDrawer`, `CommandPalette` (Cmd-K / Ctrl-K) are mounted once and surface state via `shellState`. Filter-rule authoring moved to the dedicated `/filter/workbench` route (`FilterWorkbench`); there is no longer a `FilterRulesDrawer` in the shell.
5. **`EvictionOverlay`** — gated on `?debugEvictions=1`.

The layout owns four cross-cutting lifecycle concerns:

- **Stats polling** — `getStats()` every 5s, paused on `document.visibilitychange` hidden.
- **WebSocket connection** — `proxyEvents.connect()` from `$lib/ws.svelte.ts`.
- **WS draining** — a single `$effect` walks the ring from `processedEvents` to `proxyEvents.totalEvents` and dispatches each frame into the layout-owned `SessionListStore` + `FilterRulesStore`. `Lagged` frames synthesised separately.
- **Context providers** — `SESSION_LIST_STORE_KEY`, `SESSION_DETAIL_STORE_KEY`, `COLLAPSE_STORE_KEY`, `FILTER_RULES_STORE_KEY`, plus a getter-wrapped `STATS_KEY` so child routes track `$state` reactivity.

Active session / request live in the URL (`/sessions/[sessionId]/requests/[requestId]`); the URL is the single source of truth for deep-linkable state. `shellState` (a `$state` module-singleton) holds ephemeral non-URL state.

### Navigation Structure

The left-rail `DestinationNav` groups destinations into four captioned sections. Source of truth is the `NAV` array in `frontend/src/lib/components/shell/DestinationNav.svelte`; regenerate this list from it rather than editing it here.

- **Overview** — Home (`/`), Projects (`/projects`), Sessions (`/sessions`) with its sub-pages What the judge did (`/sessions/improvement`), Guard nudges (`/sessions/improvement/guard`), Judge (`/sessions/labelling`) and Judge accuracy (`/sessions/labelling/accuracy`), Comms (`/comms`)
- **Levers** — Filters (`/filter/workbench`), Steering Monitor (`/steering`), Steerers (`/steerers`)
- **Insight** — Flagged responses (`/analysis`), Prompts (`/prompts`), Agents (`/agents`), Fleet (`/fleet`), Tools (`/tools`), Agent dispatches (`/diagnostics/agent-dispatches`)
- **System** — Memory (`/memory`), Skills (`/skills`), Proposals (`/proposals`), Memory diagnostics (`/diagnostics/memory`), Settings (`/settings`) with its sub-pages Steering (`/settings/steering`), Workers (`/settings/workers`), Assistants (`/settings/assistants`), Embedding (`/settings/embedding`), Flagging (`/settings/flagging`) and Integrations (`/settings/integrations`), Help (`/help`)

The nav is not the full route list — deep-link-only routes (`/sessions/[sessionId]`, `/sessions/[sessionId]/requests/[requestId]`, `/prompts/[promptSha256]`, `/steering/[id]`, the `/help/guides/*` pages, `/diagnostics/tool-errors`) have no rail entry. The exhaustive inventory belongs in [`ROUTES.md`](frontend/ROUTES.md); the directory listing under `frontend/src/routes/` is the fastest cross-check.

### URL Routing

The Rust binary runs **three `axum::serve` futures** sharing one `AppState` — the proxy bind on `:9988`, the inspect bind on `:9989`, and the SPA bind on `:9990`. The layout and the reason for the split are in §8, "Decision: Separate Routers for the Proxy and the Inspection Plane".

What matters for the SPA: `:9990` serves the whole `/api/*` router alongside the SPA files, so the browser never crosses ports and never needs a dev-server proxy — except when `vite dev` has taken `:9990` (`MIKE_SPA_ENABLED=0`), which is exactly why vite's config proxies `/api/*` and `/api/ws` back to `:9989`. Claude Code only ever talks to `:9988`.

### Data Flow: REST + WebSocket Hybrid

The SPA combines REST snapshots with WS deltas. The pattern is consistent across every list/detail store:

1. **REST is authoritative for list-level fields**. List stores hit `GET /api/*` on mount and treat the response as the source of truth.
2. **WS deltas trigger refetches**. `RowChanged` frames are the canonical refetch signal — list stores throttle (trailing-edge, ~500ms) and call `refresh()`. Payload-bearing variants drive mid-stream rendering and the status-pill overlay.
3. **Detail stores merge in place**. `RequestDetailStore` is a process-global LRU keyed by request id (cap 50). WS events with matching `id` mutate fields in place so `$derived` selectors stay cheap.
4. **Heavy bytes are lazy**. `RequestDetail` carries metadata only (sizes, sha, status). Bodies live behind `getRequestBody(id)` / `getResponseBody(id)` / `getRequestSentBody(id)` and stream chunks behind `getStreamChunks(id)`. `bodyCache.svelte.ts` is a bounded LRU shared by `RequestBodyCard` + `ResponseBodyCard` via `bodyFetcher.svelte.ts`'s state machine.
5. **Pagination is honest**. Every listable endpoint takes `{offset, limit}` and echoes back a `total_count` (or `total_requests`); the SPA loops only when the caller asks for it. No implicit fetch-all.

### WebSocket Protocol

Server pushes `ProxyEvent` variants as JSON over `/api/ws`. The full variant set lives in `frontend/src/lib/types.ts`. Notable variants:

- **Per-request payload**: `ModelConfirmed`, `TextDelta`, `ThinkingDelta`, `ToolUseStart`, `ToolInputDelta`, `ToolUseEnd`, `ResponseComplete`, `ResponseError`, `UsageReceived`, `DiagnosticReady`, `StreamingStarted`.
- **`RowChanged`** — `table` (one of the `RowChangedTable` variants listed in §6), `id: string`, `session_id?`, `op: 'INSERT' | 'UPDATE' | 'DELETE'`. The list-store refetch trigger.
- **`MemoryShed`** — operator-visible cap-firing signal.
- **`MemoryTick`** — per-tick in-process byte breakdown + RSS + DB pool + broadcast stats.
- **`Lagged`** — synthetic frame emitted by `api/ws.rs` when the broadcast receiver falls behind.

`$lib/ws.svelte.ts` keeps a ring buffer of `MAX_EVENTS = 1000` events with reactive `totalEvents` monotonic counter. Reconnect: exponential backoff, max 5 attempts, capped at 30s.

### REST API Endpoints

Authoritative list lives in `crates/mike/src/api/manifest.rs`; the SPA's typed client in `frontend/src/lib/api.ts` covers every route. A short index of the consumed surface:

| Method | Path | Used by |
| --- | --- | --- |
| `GET` | `/api/health` | n/a (operator probes) |
| `GET` | `/api/stats` | Layout stats polling |
| `GET` | `/api/requests`, `/api/requests/{id}`, `/api/requests/{id}/summary` | Request list + detail |
| `GET` | `/api/requests/{id}/body/{request\|request_sent\|response}` | Lazy body cards |
| `GET` | `/api/requests/{id}/stream_chunks` | Streaming reconstruction (`getAccumulatedText` derives full text by `seq_ord`) |
| `GET` | `/api/sessions`, `/api/sessions/{id}`, `/api/sessions/{id}/tool_uses` | Sessions list / detail / tool-use panel |
| `PATCH` | `/api/sessions/{id}/pin`, `/api/projects/{path}/pin` | Pin toggles |
| `GET` | `/api/diagnostics/stats`, `/api/diagnostics/findings`, `/api/diagnostics/memory` | Analysis dashboard + memory page |
| CRUD | `/api/filter/rules`, `/api/filter/rules/{id}` | Filter rules |
| CRUD | `/api/prompts/compositions`, `/api/prompts/compositions/{id}`, `/api/prompts/compositions/by-sha256/{sha}`, `/api/prompts/compositions/{id}/revisions`, `/api/prompts/compositions/export`, `/api/prompts/compositions/import` | Composition surface |
| `GET` | `/api/prompts/anomalies` | Anomalies queue |
| `GET` | `/api/prompts/compositions/by-sha256/{sha}/stats` | Composition detail KPIs |
| CRUD | `/api/agents`, `/api/agents/{id}` | Agent registry |
| CRUD | `/api/volatile-lines`, `/api/volatile-lines/{id}` | Volatile-line registry |

All non-2xx responses surface as `ApiError(message, status, url)` so callers can branch on 404 / 409 / 503. DELETE endpoints normalise 204 and 200-with-warnings into one shape.

---

## 14. Diagnostic Analysis Subsystem

The diagnostic analysis subsystem detects weasel-language patterns in Claude's responses and surfaces findings as operator-visible diagnostics. It lives in `crates/mike-base/src/analysis/` with a thin process-level diagnostics wrapper in `crates/mike-base/src/diagnostics/`.

### Module layout

| Module | Role |
|---|---|
| `analysis/analyzer/` | `Analyzer` trait, `Finding` value-object, `AnalyzerRegistry` |
| `analysis/categories.rs` | 5 concrete `Analyzer` implementations |
| `analysis/patterns.rs` | 19 compiled patterns as `LazyLock<Regex>` statics |
| `analysis/config.rs` | `AnalysisConfig`, `CategoryConfig`, `PatternConfig` persisted in `/settings` and boot defaults |
| `analysis/embeddings/` | `EmbeddingService` (HTTP client to Infinity), `chunk_text` |
| `analysis/rerank/` | `RerankService` (HTTP client to llama-server `/v1/rerank`, health, circuit breaker), `RerankConfig` |
| `diagnostics/mod.rs` | Process-level diagnostics; currently only `rss` sub-module |
| `diagnostics/rss.rs` | `read_max_rss()` wrapping `getrusage(RUSAGE_SELF).ru_maxrss` |

### `Analyzer` trait and `Finding`

```
trait Analyzer {
    fn name(&self) -> &'static str;
    fn category(&self) -> DiagnosticCategory;
    fn analyze(&self, text: &str) -> Option<Finding>;
}
```

`Finding` carries: `pattern_name: &'static str` (a stable snake_case key, the identifier an operator override is filed under), `matched_text: String`, `match_range: (usize, usize)`, `other_hits: usize` (same-category hits beyond the first), and `advice: String` (default or operator-supplied override).

Five stateless category structs implement the trait: `JustifyingShortcutsAnalyzer`, `DeflectingBlameAnalyzer`, `AvoidingWorkAnalyzer`, `FakingUnderstandingAnalyzer`, `OversellingAnalyzer`.

### Pattern catalogue

19 patterns in 5 categories (all case-insensitive `(?i)` regexes compiled into `LazyLock<Regex>` statics; a panic at static init means a build-level regex bug):

| Category | Count | Examples |
|---|---|---|
| JustifyingShortcuts | 4 | `pragmatically`, `for_now`, `lightweight`, `minimal` |
| DeflectingBlame | 4 | (model-behaviour excuses) |
| AvoidingWork | 4 | (scope-narrowing language) |
| FakingUnderstanding | 3 | (false certainty markers) |
| Overselling | 4 | (exaggerated quality claims) |

The `CompiledPattern` struct carries `name: &'static str` (the override key), `regex`, and `advice`. Pattern names are stable across versions.

### `AnalyzerRegistry` — construction and run path

`AnalyzerRegistry::with_defaults(config)` builds one entry per `DiagnosticCategory`. For each category:

1. Reads the category's `false_positive_filters` regex strings from the resolved `AnalysisConfig` (boot defaults folded together with the persisted `/settings` overlay — see §7).
2. Compiles each filter with `RegexBuilder` using `size_limit(1_000_000)` (NFA bytes) and `dfa_size_limit(1_000_000)` (DFA cache bytes). Compilation failures are fatal — logged and returned as an error at config-load time, naming the offending category and pattern. This is the **ReDoS defence**: unbounded operator-supplied regexes are rejected before they can cause catastrophic backtracking.
3. Reads per-pattern advice overrides, keyed by `pattern_name`, into a side `HashMap<String, String>`. Unknown or empty keys are silently dropped with a `debug!` log.

`AnalyzerRegistry::run(text) -> Vec<Diagnostic>` iterates the 5 entries in order:

1. Calls `analyzer.analyze(text)` — returns the first matching `Finding` for that category (extra hits counted in `other_hits`).
2. Applies sentence-context false-positive suppression: `nearest_sentence_start` / `nearest_sentence_end` extract the sentence containing the match (delimiters: `.`, `!`, `?`, `\n`); `sentence_matches_any_filter` tests against the compiled filter list. If any filter matches the sentence, the finding is dropped.
3. Applies advice override from the side-map (pattern_name key).
4. Emits at most one `Diagnostic` per category. Total output ≤ 5 diagnostics per `run()` call.

The registry is hot-swapped on `AppState` via `Arc<ArcSwap<AnalyzerRegistry>>` — config reloads replace the registry without restarting.

### RerankService

`RerankService` (`crates/mike-base/src/analysis/rerank/`, held on `AppState` beside the embedding service) is the HTTP client for a reranker served by llama.cpp's `llama-server --reranking`. A reranker reads the query and one candidate passage together and scores how well the passage answers the query; it reorders candidates the first search already found. The service posts `{"model", "query", "documents"}` to `{rerank.url}/v1/rerank`, reads `{"results":[{"index","relevance_score"}]}` and returns the scores best first. Each document is cut to 600 characters (`MAX_DOCUMENT_CHARS`) and the query to 600 (`MAX_QUERY_CHARS`) before sending.

`RerankService` remembers scores (`analysis/rerank/service/score_cache.rs`). A score is kept per (model, query as sent, document as sent), stored as a 128-bit SHA-256 prefix of each text rather than the text, for 30 minutes and for at most 50,000 pairs; when the map is full it drops expired entries first and then the oldest tenth. `rerank_counted()` looks up every document after the disabled and egress checks and before the circuit breaker and the turn lock, sends the reranker only the documents without a score, stores what comes back (a failed call stores nothing) and returns scores for all documents in the same order as a single request would, plus the number answered from memory. When every document has a score it makes no request, does not wait for the turn and does not touch the breaker or the cold-start record, so a repeated search is served while the breaker is open. `rerank()` is the same call without the count. The overnight and run-now grading passes use the same service, so they read and write the same scores. The request itself is timed as `search_phase_duration_ms{phase="rerank_request"}`.

| Setting | Default | Meaning |
|---|---|---|
| `rerank.enabled` | off | Content egress: each reranked search sends the query and candidate passages to `rerank.url`. Off on a fresh install |
| `rerank.url` | `http://127.0.0.1:11435` | A non-loopback URL needs `semantic.allow_remote_embedding`, the same permission embeddings need (`semantic/egress.rs`) |
| `rerank.model` | `bge-reranker-v2-m3` | Model name sent with each request |
| `rerank.timeout_ms` | 800 | Hard limit per request while the reranker is warm |
| `rerank.cold_timeout_ms` | 6000 (1000 to 30000) | Limit when a cold start is expected, and the wait of a call queued behind another one; a 503 "loading model" answer is retried every 500 ms until it passes. One call never waits longer than this plus `rerank.timeout_ms`. The service sends one rerank request at a time per process |
| `rerank.min_query_words` | 1 (1 to 20) | A query with fewer words than this keeps plain order and is not reranked; 1 reranks every query |
| `rerank.candidates` | 50 | How many top results a search sends to the reranker |
| `rerank.tuning.enabled` | off | Gate for the overnight tuning worker |
| `rerank.rescue_score` | -1.25 | Reranker score a result under the embedding floor, or matching only some query words, needs to stay in a reranked search |
| `rerank.rescue_min_kept` | 3 | A reranked search keeps at least this many of its best-scored results, so it never comes back empty when it had candidates |
| `rerank.search_no_project` | on | A reranked search also draws candidates from the "(no project)" project, sessions started outside any repository, merged with its own by fused rank before reranking; each such item is marked `provenance.outside_project: true`, and after reranking it is ordered as if its score were lower by `OUTSIDE_PROJECT_SCORE_MARGIN` (3.0, `search_ranking/mod.rs`), so it ranks above a project result only when the reranker scored it at least 3.0 higher (the reported `rerank_score` and the rescue cut use the real score; rows with `identifier_hits` still come first). `GET /api/knowledge/read` with the asker's project opens such a reference when the setting is on, with `outside_project: true` in the answer |
| `rerank.nightly.start_hour_utc` / `end_hour_utc` | 22 / 4 | Window in which the overnight pass may start on its own |
| `rerank.nightly.max_load_per_cpu` | 0.5 | The pass starts, and keeps grading, only while the one-minute load average per CPU is at or under this; sessions may keep working overnight |
| `rerank.tuning.lookback_days` / `min_graded_searches` / `min_gain` | 14 / 20 / 0.01 | What the tuner learns from and how large a gain it keeps |
| `rerank.lesson_pairs.min_score` | 0.5 | Reranker score that sends a lesson pair to the relation detector first |
| `rerank.related.per_thread` | 10 | Reranked related items kept per work thread card |

Settings are declared in `settings/meta_rerank.rs` and `settings/meta_rerank_nightly.rs`, edited on `/settings/reranker`, folded into `ProxyConfig.rerank` at boot and applied live through one table, `analysis/rerank/keys.rs`, by `RerankService::apply_setting`, called from the `rerank.` branch of `patch_setting` in `api/handlers/settings_01.rs`. A change of `rerank.enabled`, `rerank.url` or `rerank.model` also clears the recorded outcomes and closes the circuit breaker.

The server starts on its first connection and stops after ten idle minutes, so a cold start holds the first request open instead of answering 503. A client that keeps an idle connection open keeps the forwarder, and so the server, running; `--sleep-idle-seconds 600` makes `llama-server` unload the model after ten minutes without a request anyway, and the next request loads it again. On omit a loaded model held 80 to 200 MB of the GPU's 256 MB BAR1 window, and Chrome's video decode crashed when BAR1 ran out. A request or `health()` call that times out after connecting, while the last known state is unknown, loading or older than ten minutes, is reported as loading and does not count as a failure. A refused connection, an HTTP error, a malformed answer or a timeout on a server that answered recently counts as a failure; three in a row open the crate's `CircuitBreaker` (15 s cooldown, doubling to 300 s), and `rerank()` then returns `BreakerOpen` without calling the server. `health()` ignores the breaker so it can close it again. 503 with "Loading model" also maps to loading.

`/api/health` (`rerank` object) and `/api/capabilities` (`rerank` row) report the state from these recorded outcomes and never probe on their own, since a probe would start the server. Off, ready, idle and loading are healthy; a failing server is degraded with the last error and a remedy; a non-loopback URL without the egress permission is inert. The row does not change the overall health status, because search falls back to plain order. `mike doctor` has a `rerank` check built from the same health object; when the server does not answer it warns and names `mike setup rerank` as the fix. Source: `api/handlers/health/rerank.rs`, `doctor/checks.rs`.

### Reranked search and the search record

`search_project_knowledge` (`api/project_knowledge/rerank_page.rs`) and `recall_similar_turns` (`api/handlers/recall_turns_rerank.rs`) call `RerankService` when `rerank.enabled` is on; `recall_project_context` uses the plain order. With rerank on, the store is asked for `rerank.candidates` rows (50 by default) instead of the page size. A knowledge search fetches each candidate's text in one extra query beside `search.sql` (`store/persistence/project_knowledge/rerank_passages.sql`): the title plus the chunk of `memory.knowledge_embedding_chunks` nearest the query vector (the first chunk when the search had no vector), for artifacts, lessons, notes, comms threads and session overviews; turns and work threads are ranked on their title. Session overviews (kind `session`) are the roughly 500-character `sessions.overview` the session judge writes for each finished session that belongs to a project: `memory.knowledge_sources_with_sessions_v` (the older `memory.knowledge_embedding_sources_v` plus these rows; the older view stays as it was for builds that do not know the kind) lists them, the embedding sweep embeds the overview followed by a `Topics: a, b, c` line, `search.sql` matches the overview text through the stored vector `sessions.sessions.overview_tsv` and its GIN index `idx_sessions_overview_tsv` and returns the item with reference `session:<uuid>`, the session title (or the first 80 characters of the overview) as its title, `author.role: "judge"` and `provenance.written_by: "machine"` (it is labelled, not ranked lower), and `read_project_knowledge` on that reference returns the overview, the topics, the session's learnings, its title, first and last activity and number of operator turns. The reranker reads each knowledge item as one document: a header line `<label> | <YYYY-MM-DD> | <name>`, a newline, the title, a blank line, the passage, cut to 600 characters (`api/project_knowledge/item_header.rs`, used by `rerank_page.rs::document`, so the overnight pass, which calls `documents_for`, sends the same text and shares the remembered scores). The label is the item's `source_kind` plus the labels its provenance already carries (`note, decision` from the note's `kind`; `lesson, correction, database-migrations` from `lesson_kind` and `topic`); the date is `updated_at`; the name is the document `path`, the work thread's `slug`, or otherwise the session title in `author.session_title`, cut to 80 characters. A part the row lacks is left out with its separator. On 45 graded real searches the header put the answering result first in 35 searches against 25 without it (10 gained, none lost). The header is for the reranker only: it is never in an `excerpt`, in the first result's passage under `detail=best`, or in the search record. A recall fetches the prompt plus final reply, which the rows already carry, and sends them under the header `turn | <date of the turn> | <session title when it has one>` (the titles of the window's sessions come from one keyed lookup, `PersistHandle::session_titles`), the prompt cut to 200 characters and the whole document to 600. With a query vector, the candidate pool (`api/project_knowledge/rescue.rs`) takes every semantic hit with no score floor and matches any query word (`search.sql` `$11` turns the `&` of `websearch_to_tsquery` into `|` unless the query negates a word); after reranking, a row stays when it passes the plain floor and window or scores at least `rerank.rescue_score`. On the 14 lesson probes the true matches scored −0.79 or more and the closest wrong lesson −1.81, while their cosine scores overlapped (0.378 for a true match, 0.451 for a wrong one). A reranker failure falls back to the plain search with its floor. `POST /api/knowledge/rerank-pass` runs the overnight pass now, outside the window and without the load ceiling, until every waiting search is graded. The reranked order is cut to the requested page (`offset` and `limit` page through the reranked order, up to the first 200 results). A reranked item or turn carries `rerank_score`. On the reranked path the passage fetched for scoring is also shown: an item on the returned page without `identifier_hits` gets that passage (cut to the 600 characters the reranker reads) as its `excerpt` and `excerpt_from: "passage"`; an item with `identifier_hits` keeps its identifier-centred excerpt. Every answer carries a `rerank` object, `{"state": "reranked"|"loading"|"off"|"unavailable", "ready_in_s": n|null, "detail": sentence, "cached": n}`; `detail` is absent when reranked and otherwise says why the results are in plain order, and `cached` (present when reranked) is how many candidates took their score from the score memory. A timeout, an error, an open breaker or a refused remote URL returns the plain order. The loading state uses a fixed estimate of 4 s, the measured cold start (3.56 s). The shared logic is `api/rerank_search/`.

One knowledge search waits on as little as possible (`api/project_knowledge/retrieval.rs`). It resolves the project once and passes the resolved project to the search, then runs the search and the `embedding.coverage` count at the same time. A reranked search that draws candidates from the "(no project)" project (rows marked `provenance.outside_project`, weighted by `OUTSIDE_PROJECT_SCORE_MARGIN` in `search_ranking/outside_project.rs`, line suffix ` · outside this project`; recall of similar turns never reads that project) queries both pools at the same time; that project is looked up once and remembered for ten minutes (only when found). The coverage figures are remembered per (project id, model key) for 60 seconds, and the by-meaning size decision (`knowledge_nearest_first`, whether the project holds at least a fifth of the embedded items) per (project id, model key) for ten minutes, so a repeated search runs neither count. These maps live on `PersistHandle` (`store/persistence/project_knowledge/memos.rs`), not in a static, because project ids are per database; an error is never remembered. Timers: every database call of a search or recall is wrapped in `time_db` (`knowledge_resolve_project`, `knowledge_no_project_lookup`, `knowledge_nearest_first`, `knowledge_embedding_health`, `knowledge_search`, `knowledge_rerank_passages`, `session_titles`, `newest_turn_of_session`, `recall_turns_by_embedding`, `recall_turns_by_fts`), and `metrics::time_phase` records `search_phase_duration_ms{phase}` for the two handlers (`knowledge_search_handler`, `recall_similar_turns_handler`) and the reranker request (`rerank_request`).

`GET /api/knowledge/search` and `POST /api/recall/similar-turns` take `detail`: `full` (the default over HTTP, the shape described above) or `best`; any other value is a 400 naming both. With `detail=best` the `items` array keeps its place and order. Item 0 keeps only `reference`, `source_kind`, `title`, `updated_at`, `excerpt`, `excerpt_from`, `session_uuid` (lifted out of `author` or `provenance`), `identifier_hits` when above zero, `also` (at most three references) with `also_count` when `also_count` is above zero, and a `provenance` object holding only `written_by` and `outside_project` when set. Its `excerpt` is the matched passage extended to the stored chunk, at most 1,500 characters, with `excerpt_from: "passage"` (or the identifier-centred excerpt when it has `identifier_hits`, or the stored excerpt when the reranker did not run). Every later item is exactly `{reference, line}`, where `line` is `<label> · <YYYY-MM-DD> · <title>` of at most 120 characters (the label is the kind plus the labels the row carries, for example `note, decision` or `lesson, correction, database-migrations`; the title is cut further to fit), with ` · machine-written` when `provenance.written_by` is `machine`. The answer keeps `items`, `more: {shown_in_full: 1, pointers: n, how}` (present whenever there is a first result, also when `pointers` is 0, because `how` also asks the session to cite the reference it relies on, `Cite the reference you use.`; a best-shaped similar-turn recall carries the same `more` and sentence), `has_more`, `next_offset`, `project_uuid`, `rerank` reduced to `state` plus `detail`, `left_out` and a non-zero `ready_in_s`, and `embedding: {fallback}` only when the fallback is not null; `read_tool`, `retrieval_path` and the rest are dropped (`api/project_knowledge/best_lean.rs`). Recorded search events are written from the full answer before it is reduced. A recall under `detail=best` keeps for the first turn only `turn_id`, `reference`, `session_id`, `created_at`, `user_prompt`, `final_assistant_text` and `outcome` (no ranks, scores, token counts or tool lists), and reduces later turns to `{turn_id, reference, created_at, session_id, prompt}` (the first 100 characters of the prompt) and adds the same `more`. The MCP bridge sends `best` unless the caller passes `full` (`shape: api/project_knowledge/best_shape.rs`, `api/handlers/recall_turns_detail.rs`).

A small task (`analysis/rerank/warmup.rs`, spawned in `serve/workers.rs`) subscribes to `AppState.event_tx`; on a `RowChanged` for `Sessions` with `Insert` it calls `RerankService::health()` once, at most once per 60 s and only while `rerank.enabled` is on, so a new session starts the on-demand server before its first search.

Each of the two tools writes one row to `memory.search_events` after it has answered, from a task spawned on `AppState.tracker` (a failed write is logged and nothing else): the query, the kind filter, the references returned in order with their scores, and the rerank state. The calling session comes from a `session_id` the MCP bridge adds to these two tools from `CLAUDE_CODE_SESSION_ID` (the same trusted caller context it uses for `write_session_note`); the request is the one whose response emitted the matching `tools.uses` row, else the session's newest request. A caller that sends no session id, such as the SPA or an older `mike-mcp`, is recorded with a NULL session. The `search_events` worker (`search_events/worker.rs`, lease role `search_events_used`, every 2 minutes) fills `used_references`: a returned reference is used when the same session later calls `read_project_knowledge` or `get_operator_turn` on it, or names it in the final reply of a turn, from the request after the search through the fifth operator turn following the turn that held the search. An event stops being re-evaluated when those turns have closed or it is a day old. The SQL is `store/persistence/search_events/mark_used.sql`.

Conversation search (`search_session_content`, `GET /api/content/search`) and text search (`find_text`, `GET /api/body/find`, in all three scopes) write rows the same way (`search_events/lookups.rs`). A conversation-search row stores the query and one `{reference: "session:<uuid>", matches: <n>}` per session returned, in the order returned. The `find_text` message scan seeds its own-search calls from `tools.uses` (`find_text_own_search_tool_uses.sql`), because on a continue request the search call's `tool_use` is only in the response. A text-search row stores the needle as its query and one `{reference: "request:<id>"}` per distinct request with a match, in order, at most 50. Both tools take the calling session from a `caller_session_id` query parameter that the MCP bridge adds from `CLAUDE_CODE_SESSION_ID` (`mike-mcp/src/caller.rs`); `find_text` cannot use `session_id` for this because there it names the session to search. A call without `caller_session_id`, such as the SPA's search pages, writes no row, because a row without a session can never be marked. One `find_text` tool call can reach the route several times while the bridge waits out a slow scan; a page that is empty with `scan_complete` false writes no row, so one tool call writes one row. For these rows a returned `session:<uuid>` counts as used when a later tool call by the same session has `session_id` or `id` equal to that uuid, unless that uuid is the calling session itself, and a returned `request:<id>` counts as used when a later call has `request_id` equal to that id, or `id` equal to it on a call that is not `get_operator_turn`, `read_project_knowledge` or `work_thread_get` (the same numeric `id` means a turn id on `get_operator_turn`).

Each element of a row's `returned` array can also carry `shown`, the text of that result as it was delivered to the caller (`search_events/shown.rs`), cut to 1,500 characters and kept for the first ten results only. A knowledge search stores each result's `excerpt` under `detail=full`; under `detail=best` the log is built from the full answer for the scores and then told which shape was delivered, so only the first result carries `shown` (its passage) and the pointer lines carry none. A similar-turn recall stores the first turn's prompt and answer, joined by a blank line. The marking pass also counts a returned reference as used when the final answer of one of the turns in the event's window quotes its `shown` text: a run of at least 8 consecutive words and at least 40 characters that occurs in both, compared case-insensitively on words only (letters and digits; everything else separates words). A run that touches the same turn's prompt does not count, because the session may be quoting the operator. The pass first reads the open events of its batch with their `shown` texts and the window turns' answers and prompts (`store/persistence/search_events/open_shown.sql`, same selection and order as the `open_events` CTE of `mark_used.sql`), compares them in Rust (`quoted.rs`: at most the first 1,500 characters of each of at most ten shown texts per event) and hands the matched event and reference pairs to `mark_used.sql` as two parallel arrays that are unioned into its used set. A row without `shown` is marked exactly as before.

### EmbeddingService

`EmbeddingService` is an async HTTP client wrapper around an OpenAI-compatible embedding server (`embedding.model`, `embeddinggemma` by default, 768 dimensions). There is no in-process ONNX model — no fastembed, no native subtree, no model download at startup. The `embeddings` cargo feature is gone; the service is unconditionally compiled in. It exists in two states:

| State | Condition | Behaviour |
|---|---|---|
| Disabled | `enabled = false` in the persisted embedding settings | `is_available()` → false; every `embed_*()` call returns `EmbedError::Disabled` immediately; callers fall back to pg_trgm FTS |
| Enabled | `enabled = true`; Infinity at `url` (default `http://127.0.0.1:7997`) | Requests go through; connection errors surface as `EmbedError::Http` and callers degrade gracefully (FTS fallback for recall; embed worker retries next tick) |
| Off record | enabled, but `mike serve` attached the record gate and this process's model, URL and chunk size are not the verified model of record | `is_available()` → false; every `embed_*()` call returns `EmbedError::OffRecord` and writers skip as when disabled; `is_enabled()` still reports the setting for status pages |

**Model of record (#704).** The `memory.semantic_embedders` row with status `current` is the model of record for every vector table, not only semantic items. `mike serve` starts the record worker (`semantic/record.rs`), which attaches a gate to the shared `EmbeddingService` and runs `semantic::check::check_record` at start, every 60 s while the gate is closed, whenever the current record row changes, and daily. The check embeds the fixed canary texts (`embed_canaries`, which bypasses the gate) and compares them with the record: matching vectors verify the record and open the gate; the same model name with other vectors keeps the record and closes the gate (`SameModelOtherVectors`); another model (or chunk size) adopts a new record only when the stored `embedding.model` (`embedding.chunk_max_chars`) setting names this process's value, otherwise the gate stays closed (`NotStoredSetting`). A failed check keeps the process's write gate closed. A settings change closes the gate at once (the verified record no longer serves the config) until the next check. `mike semantic embedders adopt --execute` makes this machine's embedder the record by hand. Automatic adoption compares the previously observed record ID while holding a transaction lock shared with explicit adoption; a stale decision writes no row. Adoption keeps the inserted record ID and reads the current row directly from the database before opening the gate. If another adoption replaced it, the check refuses that row and leaves the gate closed until its canaries are checked. The record keeps the knowledge model keys it stands for (`knowledge_model_keys`). The view `state.vector_models` gives, per vector table (lessons, operator-turn chunks, semantic items, session and project vectors, knowledge chunks), `rows_other_model` and `rows_owed`, the rows from another model a reader or rebuild still reaches; the record worker samples it every 15 minutes and on every record change. `/api/health` shows it as the `vector_models` fact, degraded when this machine is off record or when owed rows remain more than one sweep after the record changed; the Wright check `vector_rows_off_record` reads the same view. Lesson similarity queries (`candidate_pairs.sql`, `find_similar_lessons`, `find_lesson_neighbours`) filter on the model. Lesson creation, proposal deduplication and consolidation carry each embedding response's model into neighbour queries and writes, including when settings change during a call or between batch items. Lesson vector repair re-embeds every live `daily`/`long_term` lesson on another model, superseded ones included.

Key properties:

- **Cheap clone**: `EmbeddingService { inner: Arc<Inner> }` — every clone shares the same reqwest client.
- **No in-process model memory**: inference runs in the Infinity OS process. The proxy's RSS does not grow when embeddings are enabled.
- **Graceful degradation**: when Infinity is unreachable, `embed_*()` returns `EmbedError::Http`. `recall_similar_turns` falls back to the pg_trgm path; the embed worker leaves rows with `embedded_at IS NULL` and retries next backfill tick.
- **Task prefixes** are chosen per model in `analysis/embeddings/prefixes.rs`: use `embed_documents` for corpus chunks and `embed_query` for recall queries. `embeddinggemma` gets `title: none | text: ` and `task: search result | query: `; `nomic-embed-text` gets `search_document: ` and `search_query: `; any other model gets none. The lower-level `embed` / `embed_batch` pass text verbatim.
- **Machine sources and one embedding per body.** A knowledge source belongs to a checkout or, since `20261115190000_knowledge_machine_sources`, to a machine: the scanner (`knowledge_scan/machine.rs`) indexes the Claude home's `agents`, `rules` (with `CLAUDE.md`), `skills` and `agent-memory` once per machine, and every project's search, read and guidance include them. Each checkout also has the built-in `instructions` source (`CLAUDE.md`, `AGENTS.md`, `.claude/rules/`, `.claude/agents/`, without the generated `mike-lessons.md`). Before embedding a batch the sweep calls `memory.share_twin_embeddings`, which copies the chunks of an embedded twin (same scope, source name, path, title and content hash) instead of calling the embedder, so a file scanned on two machines is embedded once.
- **Where a session's project comes from.** One call places a session: `PersistHandle::place_session(session, cwd)` (`mike-base` `store/persistence/project_state/place.rs`). It runs after a workspace registration commits: the proxy registers a session in the background on its first captured request that names a working directory (`proxy/engine/workspace_register.rs`; the request's `Primary working directory`, never a root guessed from its `Contents of` paths, so a request with none registers nothing), and hooks and REST register through the same store code. Inside its transaction registration only looks up the deepest location that holds the cwd (`registration_project`, `workspace/registration.rs`); it places the session after the commit (`session_tree::place::place_admitted`). A registration that names a `location_uuid`, as `mike spawn open` does, places the session at that location (`place_session_at`). The order is: (1) a cwd inside a parent session's scratchpad (`…/claude-<uid>/<encoded project>/<parent uuid>/scratchpad/…`) takes the parent's live location (`session_parent.rs`); the working-directory extractor keeps such a path whole instead of cutting it at `/.claude/`. (2) The deepest live location on this machine that holds the cwd, never shallower than the root of the cwd's main git checkout (`projects.deepest_location`). A location that holds other projects' locations (a folder of projects such as `/mnt/data/projects`) and a machine home match only their exact root. (3) A git repository found on disk at the cwd: its project is found or created (`workspace/checkouts.rs` `project_or_new`), a location is added at the checkout root, and the lookup runs again; failing that, the lookup runs once more without the git floor. (4) The machine's home project, `machine:<machine uuid>` named `<machine> home` (`workspace/home_folder.rs`), for a cwd under `$HOME` whose top-level home folder holds no other project's location (`projects.folder_holds_projects`). A home subfolder with its own `CLAUDE.md`, `AGENTS.md` or `.claude/` becomes its own location in that project; a home location is scanned only for its Claude Code memory folder and its own `CLAUDE.md`/`AGENTS.md`, because the machine-wide sources already cover `~/.claude` rules, agents and skills (`knowledge_scan/sync.rs` `builtin_specs`). (5) With none of these, a scratchpad session whose parent has a project but no location takes that project, recorded as `git`. (6) A linked git worktree in a temporary folder, which can never become a location, takes the project `project_for_repo` finds for its repository, also recorded as `git` (`project_state/adopt.rs`); worktrees under `.local/state` are left out (#733), and a clone in a temporary folder is left as it is. Anything else stays `unresolved` in the `(no project)` sentinel, which a migration seeds once so nothing creates a project row on the request path. A transient folder never becomes a location (`project_state/transient.rs`: `/tmp`, `/var/folders`, caches, `~/.local/state` other than temet-work worktrees, ask-kit `warm/cwd`, `{parent}` placeholders). A Wright engineer's requests carry `x-mike-wright-run` and no working directory, so they register at mike's checkout (`proxy/engine/wright_engineer.rs`). Only the machine that owns a session places it: a session whose `machine_uuid` is another machine is left alone. An automatic placement records `project_resolution = 'location'` with its `location_uuid`; an operator's assignment (`assign_session_project`) records `operator` with no location, and nothing re-places it. `operator` is only ever an operator's own choice: `projects.session_is_automatic` is `resolution <> 'operator'` (#663 rewrote the older binaries' `operator` rows that carried a location to `location`). When the rule gives an automatic session that has a location no location any more (its cwd moved to a transient or unknown folder), `place_session` takes it out of that location and back to the sentinel (`leave_location`), before trying rules (5) and (6). Every move goes through `move_session`, which locks the session row, moves it only if it still sits where the caller expected, and repoints its requests and project copies when the project changes. `mike resolve-session-projects` places this machine's automatic sessions that have no location (`unresolved_session_backfill.rs`); it is a dry run that prints counts and examples unless `--execute` is given.
- **The four states form one tree (temet-ai/mike#630).** Machine, location, project and session are one tree in the database: a session belongs to a machine, and a located session to a location whose project and machine it shares. Four constraints on `sessions.sessions` hold this (`sessions_machine_fkey`, `sessions_location_project_fkey`, `sessions_location_machine_fkey`, `sessions_located_has_machine`; migrations `20261212100000`–`20261212100011`, listed in [`SCHEMA.md`](SCHEMA.md#sessionssessions)). The project key has no cascade, so whatever changes a location's project moves its sessions and their copies in the same transaction (`project_merge::move_project_rows`, `move_session`); the machine key cascades, so a location moved to another machine carries its sessions' machine. A writer that places a session gives it the location's machine first (`session_tree::place::take_location_machine`); the #630 fill trigger for older binaries was dropped by #665 (`20261220100000`). Readers take a session's place from the view `sessions.session_places` through `PersistHandle::session_place(SessionRef)` and `session_places(&[i64])` (`session_tree/place.rs`).
  - **One creator.** `session_tree::admit::admit(conn, &Sighting)` (`store/persistence/session_tree/admit.rs`) is the only `INSERT INTO sessions.sessions`. It runs inside the caller's transaction and stamps the host machine: `PersistHandle::sighting` and `session_machine` return `PersistError::HostMachineNotJoined` when the handle has no joined machine. On an existing row it fills a missing machine or cwd and writes nothing when the row is complete. It never places the session, and it reports `created` to exactly one sighting. Sightings come from `SightedVia::Capture`, `Snapshot`, `Registration`, `Runtime`, `Notebook` and `Dispatch`; each gets back an `Admission` (`session_id`, `project_id`, `machine_uuid`, `location_uuid`, `root_path`, `resolution`, `created`). Pinning or setting a TTL on an unknown session answers 404 and inserts nothing (`LaunchDb::find_session_id`).
  - **Placement after commit.** `register_workspace_session_inner` admits in its transaction, and the registration upsert returns the project and source that won. If a passive sighting encounters an existing managed registration, it leaves the managed placement intact. Otherwise, after commit, `place_admitted` uses the supplied cwd to place automatic sessions. Each passive write locks the session first and then checks and locks its still-active passive registration for that same folder. This protects against an older passive task resuming after a hook has placed the session. An unchanged registration preserves both a matching cached placement and a pending lookup. A new session, a changed placement revision or a conflicting cache entry prompts a refresh. If placement or its readback fails, the next request must confirm placement again. `place_session` writes through `move_session`, which repoints requests and copies (`session_registrations` and the rest) when the project changes. `POST /api/workspace/register` runs in a task of its own on the state's tracker (`mike-launch` `api/workspace/registration.rs`), so a client that hangs up, as tether does after 300 ms, no longer takes the placement with it. A placement failure is logged and the committed registration stands; the pass over missed sessions (below) or `mike resolve-session-projects` places it. `RegisteredWorkspaceSession` carries `machine_uuid`, `location_uuid` and `root_path`; the workspace briefing's own path is the session's location root, or, for an operator-assigned session with no location, its project's root on the session's own machine (`reminders/workspace_briefing.rs` `own_path`).
  - **Who may write it.** `crates/mike/tests/tree_guard.rs` fails when a session INSERT appears outside `admit.rs`, a write of a session's machine, location or project appears outside the owning modules, the hostname is read outside `machine_identity` and `machine_state`, or `projects.machines` is looked up by name outside `machine_state` (`machine_state::named` holds the one name matcher). `serve` will not bind the proxy port without a joined machine (`serve/machine_join.rs` `bind_when_joined`; [`STARTUP_FLOW.md`](STARTUP_FLOW.md)).
- **A new location re-places the sessions under it.** Adding a location on this machine (`project_state/write.rs` `add_location`) reloads the location index and re-places the automatic sessions of this machine whose cwd's deepest location is now the new one (`replace.rs` `replace_under_location`). The moves run in batches of at most 50 sessions or about 2,000 request rows per transaction, and the location is then stamped with `replacement_done_at`. A location still owes its machine a re-placement while `replacement_done_at` is NULL: one added by another machine, or one the trigger `trg_locations_rearm_replacement` re-armed after a move, a machine merge, a change of project or a return from gone. The owning machine's location refresher claims such locations one at a time (`resume_pending_replacements`, `FOR NO KEY UPDATE SKIP LOCKED`), so a machine never re-places another machine's sessions. Beside it the location refresher runs a pass over the sessions a registration left without a project (`project_state/missed.rs`): this machine's `unresolved` sessions with a working directory that is under a known location or in a linked worktree on disk. It goes over the whole history at start, until that has succeeded once, and then every ten minutes over the sessions seen in the last 24 hours. It leaves a session alone for 60 seconds (`PLACEMENT_WAIT`) after it was first seen or last registered, and while a registration in this process holds its placing marker (`placement_hold.rs`). The move locks the session row with `SKIP LOCKED` and goes ahead only when the session still has the folder the pass read and still has no project, so a registration's own choice always stands. Placed sessions are counted in `mike_sessions_placed_late_total`; a count that keeps rising after the first pass means registrations are still being missed. The migration stamped every existing location; their older stale placements are repaired by `mike resolve-session-projects --rule replace`, which lists the automatic sessions on the machine it runs on whose live location differs from the one the placement rule gives now (`stale.rs`) and, with `--execute`, moves them in the same batches.
- **Locations move instead of multiplying.** A location keeps its `location_uuid` when its folder moves (`20261118030000_location_lifecycle`). `move_location` (`mike-base` `store/persistence/location_move.rs`) rewrites, in one transaction, the location's `root_path` and every location on the same machine under the old root (its worktrees, nested checkouts). Their knowledge sources follow without a write, because a checkout or Claude Code memory source keeps its root relative to the location (see the knowledge root kinds below). Each old root is kept in `projects.location_former_roots` by the trigger `trg_locations_former_root`, so an old path still selects the project in `mike project show` and the other selectors; a former root carries no machine and resolves through the location's current machine. A location already registered at a target path is merged into the moving one through `machine_merge.rs`'s collision merge (sessions, sources, documents, lesson file receipts); a target owned by another project is refused. It is reached through `mike project move <old> <new>` and `POST /api/projects/locations/move {from, to, machine?}`. After each knowledge scan (every 2 minutes) `workspace/checkouts.rs` `record_origins` runs `workspace/checkout_watch.rs` on that machine's locations: a worktree gets `parent_location_uuid` (its main checkout's location), a root missing on disk gets `gone_at` (cleared when it returns) and a present one refreshes `present_at` (at most every 10 minutes). For each present location the same pass reads, off the request threads, the instruction files it loads (`CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md` and `AGENTS.md` at its root, `.claude/rules/**/*.md`, `.claude/agents/**/*.md`, `.claude/skills/*/SKILL.md`; `workspace/instruction_files.rs`, no symlinked folder out of the root) with their sha256, and the default branch git's `refs/remotes/origin/HEAD` names (`workspace/git_repo.rs`). `record_location_instructions` (`store/persistence/location_instructions.rs`) writes `projects.locations.default_branch` only when it differs and `projects.location_instruction_files` only for files added, changed or gone; a gone location keeps its last record (#645). A gone location moves by itself only when it is a main checkout (no parent link) whose parent folder still exists, it was seen on disk by this code before, and exactly one main checkout of the same project on the same machine, registered after that sighting, has the same git origin or the same `.mike/knowledge.json` project id, and no other gone location claims it; otherwise it stays, marked gone. `register_knowledge_sources` updates a stale root of an existing `(location, name)` source instead of dropping it. `list_project_locations` lists each location with `worktree_of`, `worktrees`, `gone` and `gone_at`, worktrees ordered after their main checkout. When a machine merge or a move collision folds one location into another, `carry_location_links` (`machine_merge.rs`) points the folded location's worktrees, fleets and runs at the surviving location and copies its former roots to it. A project's old names are kept the same way in `projects.project_former_names` (trigger `trg_projects_former_name` on `custom_name`).
- **Knowledge source roots follow their location.** A checkout's knowledge source records a root kind (migration `20261209110011_knowledge_root_kinds.sql`): `checkout` keeps `rel_root` under the location root (`''` is the root itself), `claude_memory` keeps `memory_base` (the machine's `<claude home>/projects`) and derives the folder name from the location root with `projects.claude_project_dir`, and `absolute` keeps `root_path` as stored, for a root outside the checkout. `memory.knowledge_source_roots` gives the effective root, and every reader of a source's directory reads it. Since #663 the writers store `root_path = NULL` for `checkout` and `claude_memory` sources and match an existing source on `(location_uuid, name)` (or the machine key), so its `source_uuid` survives any move; a trigger classifies rows that other writers send with a path, and stores a `checkout` or `claude_memory` row's `root_path` as NULL. Since #664 (`20261221100005`) a CHECK keeps `root_path` set for `absolute` sources only.
- **Rules, fleets and runs are keyed by project id (#663, #664).** `rules.rules`, `launch.fleets` and `launch.runs` have no `project_path` column. A rule with no `project_id` is global. A fleet or run takes its checkout folder from its location on this machine only (`mike-fleet` `scope.rs` `fleet_folder`); a fleet whose location is on another machine is refused with an error naming the fleet, its project and that project's locations here. `define_fleet` adds a location for a folder that is a git checkout and refuses a plain folder. The path a person is shown is the location's root, else the project's key. #664 dropped the three `project_path` columns, their reconcile triggers and the path functions (`20261221100000`–`100004`). The final reconciliation migrations (`20261219100002`–`100004`) repointed merged-away ids, resolved path-only rows again and archived what was left: rules soft-deleted, fleets and runs kept with no project.
- **A project merge keeps each session's resolution.** `merge_project_into` (`crates/mike/src/store/persistence/project_merge.rs`) moves the source project's sessions, requests, lessons, locations and the other project-keyed rows to the target, then its filter rules, fleets and runs by `project_id`, and its recall topics (a target row is replaced only by a newer answer of the same kind, or a mapped answer under 24 hours old over an unmapped one). Sessions keep their `project_resolution`, so an automatic placement stays re-placeable. The source is marked `merged_into_id`; every lookup resolves a merged project to its target.
- **How the proxy confirms placement (#783).** `LocationIndex` holds local locations for path lookup. Only committed session placement can supply a project to request shaping. `SessionPlaceMap` holds up to 2,048 UUIDs, including pending and negative entries. Boot seeds recent local sessions seen within 24 hours. A cold UUID shares the [request prime deadline](REQUEST_FLOW.md#at-a-glance) with memo loading. Two distinct reads can run at once and concurrent requests for the same UUID share one read. The proxy withholds project material when placement is unknown. Admission and read results carry `placement_revision`. Local tokens fence loads across invalidation and eviction. The session follower reconciles resident entries in batches of 64 and can reseed free slots. Refresh failures retain dirty scopes for retry; followers acknowledge a read-before-refresh durable generation only after successful apply. Their independent ten-minute reconciliation deadline checks for missed notifications, and dirty sets coalesce to a full refresh when their bound is reached. Three refreshers follow rows of `memory.change_generations` through `refresh::follow_generation`, which wakes on a `change_generations` notice and at least every 10 minutes: the location refresher (`project_locations`: reloads the index, then resumes pending re-placements), the recall topics reload (`recall_topics`) and the filter rule follower (`filter_rules`). `start_project_state` (`mike-features` `state/construction.rs`) loads the index and the map and starts the location, session and filter followers at boot; the recall topics store starts its own.
- **Knowledge sources are embedded with a header.** The knowledge sweep (`embed_worker/knowledge.rs`) embeds each chunk of a source through `embed_titled_chunks`, with the source's `header` from `pending_embeddings.sql`: `<label>: <name>`, whitespace collapsed and cut to 120 characters, no date. The label is the kind plus the labels the item has, the same wording as the reranker header (`note, decision`; `lesson, correction, database-migrations`; `memory` and `skill` for artifacts of the `claude-memory` and `skills` sources; the kind alone otherwise). The name is the item's own title (document title, note title, mail thread subject, session title of a session overview, work thread slug for a thread entry), otherwise the title of the session the item came from; with neither the header is the label alone. For `embeddinggemma` the document prefix becomes `title: <header> | text: `; for any other model the header is the first line of the text, after the model's document prefix. Every chunk of a source carries the same header; the stored chunk `body` and the query side are unchanged. The form `<label>: <name>` is assembled once, in the last `SELECT` of `pending_embeddings.sql`.
- **The knowledge sweep embeds only what changed.** Each knowledge kind is a row in `memory.knowledge_kinds` naming the view its text comes from, and each table its sources live in is a row in `memory.knowledge_kind_watches`, whose trigger (`memory.track_knowledge_item()`) adds, marks or removes the source's row in `memory.knowledge_items`. Every 30 s the sweep's leader checks, in memory, whether anything can be waiting: a sweep that ends with nothing due marks the knowledge items fresh until the next waiting item's `ready_at` (at most an hour), and a statement-level trigger on `memory.knowledge_items` sends `proxy.row_changed` (table `knowledge_items`) whenever a statement leaves a row waiting (migration `20261130100000_knowledge_items_row_changed.sql`, `embed_worker/knowledge_gate.rs`). Only then does it read the waiting, due items through a partial index, read their text from the kind's view by id, embed them and clear the mark; an idle tick reads nothing. Embeddings hang off items by a foreign key, so deleting a source deletes its vectors. When the leader takes the lease and then daily it runs `memory.reconcile_knowledge_items` per kind to add anything a trigger missed, and after a model change it marks every item on another model once (`embed_worker/knowledge.rs`, `store/persistence/project_knowledge/items.rs`). A new kind needs no code: `memory.define_knowledge_kind` (inspect routes `/api/knowledge/kinds*`, page `/settings/knowledge`, `api/project_knowledge/kinds.rs`) takes a table with its key, title, body and project columns (or the name of a view), creates the view, the watch and its trigger, and refuses a bad definition with SQLSTATE `MK400` (HTTP 400 with `error` and `field`). When an item is embedded the sweep also writes its `name`, `label` and `search_tsv` into `memory.knowledge_embedding_state`; search serves every non-built-in kind through one arm over those rows, and rerank passages and guidance join the state by `reference` (migration `20261115140000_knowledge_kind_definitions.sql`). The `project_knowledge` capability row turns `degraded`, with the kind named and a pointer to `/settings/knowledge`, when an enabled kind has failed items or its oldest waiting item has been due for more than 5 minutes (`api/project_knowledge/health_kinds.rs`).
- **Prefix versions and the two keys readers accept.** The prefix version of `embeddinggemma` is `embeddinggemma-v2` (`embeddinggemma-v1` was `title: none`). `embed_worker/knowledge_key.rs` builds `model_key` from it, so every knowledge source embedded under the previous key counts as stale and the sweep embeds it again, one source at a time. Until it has, search by meaning must still find it: every reader that decides what the embedded rows are (`search.sql`, `nearest_first.sql`, `rerank_passages.sql`, `guidance.sql`, `embedding_health_*.sql` and the state counts in `embeddings.rs`) accepts the keys of the current and of the previous prefix version of the model (`ModelKeys`, `store/persistence/project_knowledge/model_keys.rs`, bound as an array with `= ANY(...)`), and only the sweep's candidate query treats a row under any key but the current one as stale. The coverage object of a search answer and the knowledge capability row count `ready` under either key and report `current_version`, the rows already under the current key, so the progress of the re-embed can be read from either. A model with no previous version accepts its one key. The score floor and window for `embeddinggemma` (`ScoreFloor` in `prefixes.rs`) were measured for the `title: none` form and are unchanged until measured again after the re-embed.
- **RSS attribution**: `attributed_rss_bytes` is always zero for the HTTP backend — model memory lives in the Infinity process, not this one.

`chunk_text(text, max_chars)` splits text into chunks ≤ `max_chars` characters (default 1500) for the 512-token model limit. Split-point priority:

1. `\n\n` (paragraph boundary)
2. Sentence break (`. `, `! `, `? `)
3. Any whitespace
4. Hard split at Unicode char boundary (never mid-codepoint)

No characters are dropped. Used by the embed worker before batching across turns.

### Reranker server (on demand, one machine serves the others)

A second external process, set up by `mike setup rerank` on a Linux machine with an NVIDIA
card: llama.cpp's `llama-server --reranking --pooling rank` (pinned build `b11895`, Vulkan)
serving `bge-reranker-v2-m3` (Q8_0 GGUF), both downloaded with their SHA-256 checked into
`~/.local/share/mike/`. It reranks a search's candidates by reading the query and each
candidate together; it finds nothing the first search missed. Wire format: `POST /v1/rerank`
`{model, query, documents}` → `{results: [{index, relevance_score}]}`; `GET /health` answers
503 while the model loads and 200 when ready.

Three systemd user units, templates in `scripts/systemd/` compiled into the binary, keep it
off the graphics card when no one is searching:

| Unit | Role |
|---|---|
| `mike-stack-rerank.socket` | Listens on `0.0.0.0:11435`, so the Mac's and infra's mike call this machine directly (omit's inspect API is loopback-only) |
| `mike-stack-rerank-proxy.service` | `systemd-socket-proxyd --exit-idle-time=600 127.0.0.1:11436`; started by the first connection, exits after 10 idle minutes |
| `mike-stack-rerank.service` | `llama-server` on `127.0.0.1:11436`, `StopWhenUnneeded=yes`, so it stops with the forwarder; `--sleep-idle-seconds 600` unloads the model after 10 minutes without a request even while the forwarder runs; `ExecStartPost` holds the first connection until `/health` is 200 |

mike itself never starts or stops it. `rerank.url`, `rerank.model` and `rerank.enabled`
(set by the setup step through the running proxy) tell the search tools where it is.
`deploy-proxy.sh` does not install these units: they are not part of `STACK_UNITS`.

### Overnight reranker grading and ranking tuner

The ranking values are settings (`search.ranking.lexical_weight`, `semantic_weight`, `semantic_floor`,
`semantic_window`, `kind_weights`; group "Search ranking"). They reach the running proxy the way
`rerank.*` does: `RerankService::apply_setting` on a write through the settings API and
`apply_stored_setting` from the running-service sync (`settings/running_services.rs`), which applies
the stored values once when it starts and again on each in-force publish, so search ranks with the
stored values from the first request after a restart. `RerankService::ranking()` is a `RankingConfig`
the handlers read without a query. `api/project_knowledge/rerank_page.rs` reorders the
candidate rows the (untouched) search SQL returns with `search_ranking::order` whenever the config is
not the default, then reranks and cuts the page as before; with the default config the answer is
unchanged. `order` is pure and the night's replay calls the same function, so both score with identical
arithmetic.

The `rerank_nightly` worker (`rerank_nightly/mod.rs`, lease role `rerank_nightly`, every 10 minutes)
does nothing unless `rerank.tuning.enabled` is on, the hour is inside the quiet window (the
`judge_lessons.quiet_*` settings, default 22-04 UTC, `QuietBudget::in_window`), no primary request
came in during the idle period (`judge_lessons.quiet_idle_secs`, default 300 s) and this machine holds
the lease. It then grades up to 200 recorded `search_project_knowledge` events that have a session, a
non-blank query and final `used_references` (used or not), one at a time and checking for activity
before each, together with every event whose grade an older grader wrote (`memory.search_grades.grader`
below `rerank_nightly::grade::GRADER`, so a grader change grades the old rows again):
`rerank_nightly/grade.rs` re-runs the plain search for 200 candidates, reranks all of them in chunks of
25 and stores the candidates, the reranker's scores and the position of each used reference in the plain
and in the reranked order in `memory.search_grades`. It also grades each of the first ten results the
search returned, from that result's own text: the re-run's document when the re-run found it, else its
stored passage read by reference in any project (`knowledge_rerank_passages`), else the `shown` text
the search delivered. The reranker scores the text against the query and against the asking turn's
prompt, and the `search_grade` Jev point (below) decides relevance; the relevant references go to
`relevant_references`. When nothing is left to grade and no tuning run has
been recorded since the quiet window opened, `rerank_nightly/tune.rs` reads the last 14 days of grades
that have a used or relevant reference (at least 20, else it records a `too_few_grades` run) and runs
`search_ranking::tuning::tune`: coordinate descent over
the five settings from their stored values: the baseline is built from the `search.ranking.*` rows in
the in-force snapshot, not from the running service, and when the running service differs the tuner
logs the differing keys and re-applies the stored values before tuning, so it never measures a change
against the defaults. A candidate value is kept only if the share of used and
relevant references landing in the top 5 improves by at least 0.01 and no result kind's share drops; at most one
change per setting per night. A kept change is written with `SettingsService::set_with_source` as actor
`rerank_tuner` (detail: before, after, score_before, score_after, graded_events) and applied to the
running service; every run is recorded in `memory.search_tuning_passes` and every setting's kept change
or best rejected candidate in
`memory.search_tuning_runs`.

After tuning, and under the same quiet window, idle check before each unit of work and lease, the night
pass builds two more derived sets. `rerank_nightly/candidates.rs` visits each open work thread (any status
but done, complete, parked or superseded) that is due. The database decides which threads are due
(`threads_due_for_card_candidates`, one statement given the start of the current quiet window), so the
answer survives a restart or a move of the worker lease: a thread with no rows is due when its project has
knowledge beyond the thread's own entries; a thread whose title, goal or checkpoint changed after its rows'
`built_at` is due at once; a thread last checked before the window start is due when its project gained a
lesson, thread entry, session note or operator turn since; a thread checked inside the window is not due
again, and a thread with no query text never is. A reranked result equal to the stored rows still sets
`built_at = now()`, which is how a check is recorded; only inserts and deletes bump `thread_card_sources`.
The query text is the thread's title, goal and the latest
checkpoint's tldr, where_we_are and next_up, cut to the reranker's 600-character query cap. It runs the
project's knowledge search for 100 candidates (the query's terms joined with `or`, so a long text matches
documents that share any term; the embedding comes from the text as written), keeps lessons, thread entries
(stored as `entry:<id>`), notes and turns, drops every entry of the thread itself, reranks the rest in
chunks of 25 and replaces the thread's rows in `work.thread_card_candidates` with the top 10 in one
transaction. A reranker failure leaves the thread's rows alone and ends the pass. The card worker
(`memory_keeper/cards/build.rs`) reads the best three rows per thread that are still live (a lesson that
passes the `list_injectable_lessons` predicate, a note that is not superseded, archived or rejected, an
entry or turn that exists), ordered by score descending then reference ascending, and renders a `Related`
section after `Unmet asks` (120 bytes; lessons show the reference and the first line cut to 80 bytes). The
section is the first to go when the card is full and is absent when a thread has no rows, so such a card is
byte-identical to one built before the table existed. A write to the table bumps `thread_card_sources` and
counts as a source change, so the card is rebuilt.

`rerank_nightly/lesson_pairs.rs` takes, for each project with embedded lessons, the pairs
`find_candidate_relation_pairs` returns at the configured `lesson_relations.candidate_distance_threshold`
plus 0.10 (capped at 0.6), at most 300 by distance, and reranks each lesson against its partners in both
directions. Pairs whose larger score is at least 0.5 are upserted into `memory.lesson_pair_candidates`.
`mike detect-lesson-relations` first judges the unjudged queued pairs (`run_detection_on_reranked`, highest
score first, at most 100) through the same `detect_one_pair` as the distance pass, marks them judged, and
tells the distance pass to skip them. The worker never writes `memory.lesson_relations`.

---

## 15. Operator-Turn Lifecycle

An **operator turn** represents one complete human-prompt / assistant-response exchange across potentially multiple internal requests. The lifecycle is managed in `crates/mike/src/store/persistence/` (`record_request`, `request_record_turn.rs`) and in the embed worker under `crates/mike-base/src/store/operator_turns/`.

### Two-state model

| State | Condition | Semantics |
|---|---|---|
| **OPEN** | `closed_at IS NULL` | The trailing turn of a live session. Receives trailing-edge extensions. |
| **CLOSED** | `closed_at IS NOT NULL` | Frozen, immutable. No further writes except `embedded_at`. |

At most one turn per session is OPEN at a time, but **nothing in the database enforces it**. The `operator_turns_one_open_per_session` partial unique index that used to was dropped in the 2026-06-04 squash (§5). The invariant is maintained by the write path below — the `SELECT ... FOR UPDATE` in step 1 serialises the close-then-open against concurrent settles for the same session — and by the observed shape of the traffic, not by a constraint.

### Trigger predicate

A lifecycle write (close-then-open) is triggered only when:

- `turn_origin ∈ {primary, primary_first}` (not a sidecar title request)
- the request carries no `x-claude-code-agent-id` (an agent id decides the lane before the text is read, so such a request is stored `subagent` or `workflow_subagent`)
- either `turn_type = user_prompt` and `dossier::genuine::classify_prompt` calls the prompt a person's (opens a row with `opened_by = 'operator'`), a launching program's (`opened_by = 'launcher'`) or an in-lane machine event (opens a row with `opened_by = 'machine'`); a probe (activity label, analysis probe, session recap) touches no turn
- or `turn_type = tool_loop`, the text typed after the tool results is a person's or a launching program's prompt (`TurnDisposition::PromptInLoop`, `LauncherPromptInLoop`), and it is a new prompt typed into the loop: the text starts with `[Request interrupted by user` or `The user sent a new message while you were working:`, or the request's `x-claude-code-prompt-id` (`requests.claude_code_prompt_id`) is set and differs from the prompt id on the start request of the session's newest turn. This opens a row with `opened_by = 'operator'` or `'launcher'` (`turn_lifecycle/prompt_in_loop.rs`, temet-ai/mike#574). A tool loop under the same prompt id with other text, such as a skill's `Base directory for this skill:`, does not.

Non-matching requests (other tool loops, sidecar requests, agent lineage) only extend the trailing edge of the current open turn. A plain-string user message is a raw tool-result payload only when it parses as a JSON object or array, so a plain-string `[Request interrupted by user] …` is typed `user_prompt`. `docs/OPERATOR_TURN_ATTRIBUTION.md` has the full disposition table.

### Who wrote a prompt (temet-ai/mike#696)

A program types into a session through the same terminal a person uses, so nothing on the wire marks its text. `classify_prompt` (`crates/mike-base/src/wire/genuine/`) gives every prompt one author, `PromptKind::author()`:

| Author | Kinds | Turn opened |
|---|---|---|
| `launcher` | `launcher-prompt` | `opened_by = 'launcher'` |
| `peer` | `teammate-message`, `mailbox-delivery` | `'machine'` |
| `harness` | every other machine kind | `'machine'`, or none for a probe or a subagent's request |
| `person` | `operator` | `'operator'` |

The rules run in this order, and the first that matches decides:

1. Program markers and Claude Code's templates in the text (`templates.rs`, rule `a`). The markers come first, because two of the loop-wakeup templates match anywhere in a text and a program's brief can quote them. They are a prompt that starts with `TemeT:` or `temet-work:`, TemeT's resume prompt (`Round N of … on #N: you are step N now.`), temet-work's openings, and, for a peer, `<hc from=…>`. They are also read inside Claude Code's wrapper for a prompt typed while a turn runs.
2. The envelope of the unstripped message, then agent lineage or a harness author (rules `envelope` and `c`).
3. What the session's start says (rule `session`, `SessionPromptFacts`). A request whose user-agent entrypoint is `sdk-cli` comes from a print run, so all its prompts are the program's. The first prompt of a session is the program's when `sessions.sessions.launcher` names a program, or when `mike_spawn` launched it with a brief (`launch.launches.prompt_present`). Later prompts in such a session are read by their text alone, so a person who types into a stage session stays `person`.
4. Otherwise a person wrote it. Only these reach the `text_origin` question (`proxy/engine/text_origin_gate.rs`).

`store/persistence/opening_launch.rs` reads the facts for rule 3 once, for the classification row and for `opened_by`, so the two agree. "First prompt" needs both the `primary_first` origin and no earlier operator turn in the session, because a restarted mike can mark a later request `primary_first`.

A launcher's turn is reacted to by the program's next prompt and a person's turn by the person's next prompt (`wire/genuine/stream.rs` `reply_kind`), so `turn_facts.next_genuine_*` of a launcher turn points at a launcher prompt. The turn judge judges both, a launcher's turn under its own question set. Its verdict stays in `memory.turn_verdicts` and is not projected onto the turn's outcome. Every reader that means the operator's own words keeps to `turn_facts.prompt_kind = 'genuine'` or to `opened_by IS NULL OR opened_by = 'operator'`: the steerer's recent reactions, corrected turns, repeats, lessons and learning. The supply verdict judges a lesson sent into a launcher's turn too, with the program's next prompt named as the program's. A session is named after its first prompt, a person's or its launcher's.

`mike dossier-backfill --from <date> --stage all --execute` applies the rules to history. It reclassifies each prompt an older `CLASSIFIER_VERSION` wrote and rewrites `opened_by` on rows that say `operator` or are NULL, including turns opened inside a tool loop, which have no classification row. It never touches `machine` or `agent` rows.

### Write path in `record_request`

On each settled request the write path does the following, all within the request's single `record_request` transaction. The steps below describe the turn rules (the SQL is the shape of the older `snapshot_request` write, which now runs only on the repair path); the current code is `request_record_turn.rs` and, for a request whose turn follows from its own facts, `turn_lifecycle/inheritance/inherited_turn_for.sql`. A new turn's id comes from `memory.operator_turns_id_seq`:

1. **Lock the current open turn** (if any):
   ```sql
   SELECT turn_id FROM mike.operator_turns
   WHERE session_id = $1 AND closed_at IS NULL
   FOR UPDATE
   ```

2. **If this is a user-prompt request**:
   - UPDATE the open turn:
     ```sql
     SET closed_at = NOW(),
         outcome = 'unknown',
         outcome_evidence_request_id = $2   -- the request that triggered the close
     ```
   - INSERT a new open turn anchored at the current request:
     ```sql
     ON CONFLICT (session_id, start_request_id) DO NOTHING  -- idempotent re-settle
     ```
   The `outcome_evidence_request_id` column stores the ID of the next user-prompt request (the evidence that the prior turn was acted on). `operator_turn_text_v` reconstructs outcome evidence text via `last_user_message` on that request.

3. **If this is a non-prompt in-session request** (tool loop, streaming continuation):
   - UPDATE the open turn's trailing edge only:
     ```sql
     SET end_request_id = $2, end_request_created_at = $3
     ```

4. **If no open turn exists yet** (pre-prompt sidecar requests): no-op — the first user-prompt creates the initial open turn.

`close_aborted_request_in_db` (`store/request_stub.rs`) is called for requests that settle with an error; it writes the request once with its error and closes the open turn (`closed_at = NOW()`) without stamping an outcome, so a timed-out or cancelled turn keeps the default `unknown` outcome until the turn judge grades it. It resolves a tool loop the same way, so an aborted request carrying a new operator prompt gets a turn of its own. Migrations `20261228100000`–`20261228100002` gave the turnless tool-loop prompts of the 14 days before #574 closed turns.

### Read-side views

Aggregate columns (`tool_call_count`, `files_touched`, `tools_used`, `agents_dispatched`, `weasel_findings_count`, token counts, `duration_ms`) are **not stored** on `operator_turns`. They are computed on demand by:

| View | Source |
|---|---|
| `operator_turn_aggregates_v` | COUNT/SUM over `tool_uses`, `tool_results`, `agent_dispatches`, `requests` between `start_request_id` and `end_request_id` |
| `operator_turn_text_v` | `last_user_message` from the first request of the turn; `accumulated_text` from the last |
| `file_touches_v` | Distinct file paths extracted from `tool_uses.input` for Read/Write/Edit calls |

`TURN_SELECT_BASE` in `store/persistence/operator_turns/` joins all three views plus the evidence request to produce the full `OperatorTurnRow` in a single query.

### Turn facts

`memory.turn_facts` holds one row per closed `operator_turns` row: the opening prompt's kind and rule as of `built_at` and as of `closed_at`, the operator's next genuine message and whether it is resolved, pending or the session settled without one, the character offset where sidecar text starts (`text_cut_at`) with the per-origin `text_spans`, the stop reason, `interrupted`, `aborted` and `close_cause`, the checks the turn ran (`checks_run`), how the non-sidecar text ends (`ended_on`) and the session class. The row is a cache derived from captured data by `dossier::build`; nothing is copied from assistant text, only offsets and ids ([`SCHEMA.md`](SCHEMA.md)).

The builder is its own worker (`dossier/worker.rs`), not part of the steerer loop. It subscribes to `OperatorTurnClosed`, debounces per session (`dossier.flush_interval_ms`), and builds each affected session in one batch: classify any prompt not yet classified by the current classifier, set `operator_turns.opened_by` where it is NULL or says `operator` for a prompt that no person wrote, load the session's prompt stream, resolve every closed turn, compute the text, stop and check facts for turns that are new or stale, and upsert the batch in one statement that writes nothing when no value changed. The idle reap and the abort path send no event, and the broadcast bus can lag, so a backstop tick (`dossier.backstop_interval_secs`) finds closed turns without facts, pending facts that a later message or the settle window can resolve, facts built by an older builder, and requests attached after the build. The turn judge's sweep calls the same batch function for the turns it claims. A circuit breaker stops a failing builder after five consecutive failed batches and leaves the sessions to the backstop. `mike dossier-backfill` runs the same code over history.

### Thread cards (memory-keeper)

`memory_keeper/worker.rs` keeps one card of at most 1,500 bytes per open work thread in `work.thread_cards`, so a session continuing a thread can be handed its state without a query on the prompt path. It is a background worker spawned from `serve/workers.rs` when the `memory_keeper` toggle is on; it re-reads the toggle each tick and exits when it goes off. One machine builds: the worker holds the `memory_keeper_cards` lease (`persist.worker_role_admission`) and does nothing without it. The in-process event bus is not used, because a write made through another machine's mike never reaches it; the change signal lives in the shared database instead. Every 10 s the worker reads the `thread_card_sources` row of `memory.change_generations` (one primary-key read); when it moved, it rebuilds the open threads whose own sources (thread, state, log, session links) are newer than the card's `source_max_at`. Once a minute it runs one set-based sweep from the open threads, through `work.thread_sessions`, to the newest thread-tagged note, promise and live verdict, and rebuilds the threads whose busy sources moved. A batch of dirty threads is read with six set-based queries under `try_join!` (`work_threads/cards/inputs.rs`), rendered with per-section byte budgets that sum to 1,500 and shorten an item before dropping one (`memory_keeper/cards.rs`), and written with a hash-guarded upsert followed by an update of `source_max_at` that the `thread_cards` trigger ignores. A circuit breaker pauses the worker after three failed passes; a failed build leaves the old card. The `memory_keeper` row of `/api/capabilities` reports Active, Degraded (last build failed), Inert (lease held elsewhere, or the toggle is on but the worker is not running) or Off. No model is called.

Every machine, leader or not, holds the open threads' cards in memory (`state.keeper_snapshot`, `memory_keeper/snapshot.rs`), reloaded by the same loop when the `thread_cards` change counter moves (`memory_keeper/refresh.rs`). At prompt time `memory_keeper/supply.rs` resolves which open thread the prompt means from that snapshot alone: a named slug or ticket, a session linked to the thread, the session's checkout directory, a non-default branch, recency, and shared words (`resolve.rs`). It returns one card, a short list when two or three threads are close, or nothing. Every session is supplied; the 2026-11-09 to 2026-12-04 holdout, in which one session in five got no card, is ended. The card reaches a session through the route its client already uses: the `memory_keeper` block of `POST /api/sessions/{id}/context` when tether asks for it in `serves`, the `memory_keeper` field of `/api/lessons/for-prompt` for the mike mod (outside the lesson arms), both behind `client_serves_memory_keeper`, or the `memory_keeper` pipeline stage for a session neither serves. Each block is wrapped as `<system-reminder source="memory-keeper">` with a `[keeper:<hash>]` marker and is byte-identical for the same card. Each supply is recorded to `memory.keeper_supplies` from a spawned task after the answer.

A card goes to a session only when it holds something the session does not (#465). The snapshot carries, per open thread, its newest `work.thread_log` ord, the newest ord each writer session wrote and the newest ord written by no session (`open_thread_cards`). Each machine keeps in memory the thread ord each session last received (`state.keeper_seen`, `SeenOrds`), advanced when a one-thread card goes out (tether and mod: when `card_for` returns it; proxy: after the stage appended it), pruned to the open threads when the snapshot reloads, and not kept across restarts. A picked thread is supplied when the session never received or wrote it, or when an entry by another session (or by none) is newer than both the session's own newest entry and its last receipt; otherwise supply declines with resolution `session_current` (proxy reason code `memory_keeper_session_current`). A short list keeps only the threads with news. A promise or verdict changes the card's hash but adds no log entry, so it causes no re-send. Each card also has a stale variant (`work.thread_cards.stale_text`): without Where we are and Next up, with a line naming the checkpoint date and asking the session to read the thread and checkpoint before acting on it. It is supplied once the thread's checkpoint (`work.thread_state.updated_at`) is more than 24 hours old; the header of both names the checkpoint date. Paragraphs that open "The tether plugin sent a message:" or "Another Claude session sent a message:" are machine text: a seat's brief that arrives as mail is a silent ask, and only a thread slug it names (or the session's own links) picks a thread.

memory-keeper does not supply earlier work for prompts that point at the past. Two designs were tried on 2026-11-10 against the 23 labelled past-pointing prompts and removed: reranked knowledge search put the answer's session in its top three for 3, and a time-window lookup by meaning for 9 while supplying three unrelated sessions for the other 14; reranking those candidates gave 1 right and 8 wrong. The `earlier` value of `memory.keeper_supplies.resolution` is left from those trials and is no longer written.

### Turn guard

`steerer/guard/` is the `turn_guard` kind behind JC14's kind seam (`steerer_eval/guard_seam.rs`), evaluated last in each fleet window after the response has reached the client, and on the quiescence sweep for the wait question. It exempts agent requests, fleet seats, templates, synthetic, subagent and workflow sessions and machine-opened turns before anything else, except that the done question is still asked on a machine-opened turn (`machine_opened_released` in `guard/exempt.rs`), because a session most often reports work as done in the turn a task notification or mail opens. A turn's change and observation facts (`store/persistence/steering_facts/calls.sql`) read the tool calls from the last turn the operator opened up to this one, so a turn opened by a notification sees the change the operator's turn made; `STEERING_FACTS_VERSION` 2 marks rows computed that way. Then each question's gate (the phrase gates ported from JC00d plus facts: a live corrected reaction for relapse, `wait_backing = none` for the wait with a phrase arm at turn end and a phrase-free arm when quiet, an in-force directive authorising a non-boundary step for the hand-back, `observed_after_change = false` for done) decides whether a model call is made. One call covers every open question; relapse and the wait get a provisional 2-of-3 quorum with the first vote recorded beside it. In JC16 every answer is a shadow row and nothing is delivered; `guard::label` labels the rows from the operator's next genuine message and JC13's session-end labels on every fifth quiescence tick, and `/settings/steering`, `GET /api/steering/guard/metrics` and `mike guard report` show the funnel, precision, recall and the exemption audit.

### Promoted guard questions

A question an operator promotes (`steerer/guard/promotion/service.rs`, after the gate in `promotion/gate.rs` passes or with an override reason) is dispatched as a live evaluation. Each would-fire draws an arm from the policy's salt (`guard/holdback.rs`): held back (no intervention, labelled from the next message like a shadow row) or treated, which `steerer_eval/guard_delivery.rs` writes as an intervention queued for the next request at once, with a due time when the question wakes. Before the arm is drawn the guard asks the session's note rule (`steerer/note_policy.rs`) with the question's fixed need (relapse, the wait and done are high; the hand-back is medium). A refusal is recorded as the live decision `exempt` with the rule's reason (`session_note_limit`, `quiet_after_wrong_note` or `need_below_level`) and joins neither arm, so the trial compares only notes that could have been sent. The guard still judges such a turn, because its shadow rows and its labels measure the question, not the delivery. `quiescence_worker/due_wakes.rs` pushes due wakes on its 60 s tick if they are still undelivered and the session is idle with an open stream, and records reach for both arms. `promotion/effect.rs` estimates the causal effect from the holdback arm on the first turn that carried or would have carried the nudge, and `promotion/demotion.rs` demotes a question hourly on lost precision, measured harm or too many wrong wakes. The precision window (`fetch_live_precision_window`) counts only live labels dispatched since the question's latest promotion to `append` or `wake`, so a promotion is judged on its own fires, not on labels from an earlier live period: on 14 Nov 2026 `unobserved_done` was demoted 24 minutes after the operator promoted it, on 18 labels from 28 and 29 Sep. The Wright check `steerers_evaluating` (migration `20261205100000`, cadence `regular`) reports the turn guard or the verifier when its row is missing, deleted or disabled, or when it wrote no evaluation in the last 6 hours while at least 20 operator turns closed; both were soft-deleted from 20 Nov to 4 Dec 2026 and nothing noticed.

### Cross-session calibration and directive proposals

`cross_session/` runs a 60 s worker that holds the guard's cross-session snapshot: the newest `eval.rollups` generation that carries `steer_calibration` rows (a later generation holding only other families, such as the manual `action_effect` rollup, is skipped), whose calibration rows are JC18's candidate bins over guard evaluations with operator, session-reply, shadow or holdback labels, split by label source, plus fact-conditioned base rates (written by the `guard_calibration` rollup family), the thresholds in force from `steering.guard_thresholds`, and its settings. The guard reads only the snapshot: `steerer/guard/threshold_select.rs` picks each question's threshold (project, then global, then static) and `calibration_input.rs` adds the `cal-v1` block when the input mode is live. On a new generation the worker runs the threshold pass and the SQL-only directive proposer. The pass counts each question's labels per source at the weights in `guard.threshold.weight.*`, then runs the Wilson lower bound walk, hysteresis, cooldown and wake floor; it also writes one `fire` row per verifier and monitor-over-sleep steerer from their labelled fires, which `steerer_eval/steps.rs` reads through `effective_fire_threshold` when `guard.threshold.mode` is `apply`. Every pass records its outcome, including why it wrote nothing useful, in `steering.threshold_pass_runs`. The worker then then republishes the guard's bundle when anything it describes changed. `CrossSessionSnapshot::load_as_of` rebuilds the snapshot at any past time.

### Steering facts

After the facts and entry steps, the builder fills three steering facts for each closed turn, as of its `closed_at` (`dossier/steering_facts/`): what backs a wait (a running registry work item, a scheduled wake, a live monitor, an unanswered message to a live peer, a wait the operator asked for, `unknown` for Monitor, ScheduleWakeup and CronCreate launches the registry does not parse yet, or `none`), whether a reading or checking call with a result followed the turn's last change (the tool-effect table in `tool_effect.rs`, reusing the builder's check classifier), and the session class with its rule and evidence from the builder's classifier. No LLM is called and nothing leaves the machine. `SteeringFacts::as_of(session, turn, t)` computes the same facts for any moment without writing anything; every source it reads is bounded by `t`, so a later backing event never changes an earlier answer. The steerer dossier carries a `steering_facts` section for the evaluated turn; the judge dossier does not. `mike dossier-backfill --stage steering-facts` refills rows below the current `STEERING_FACTS_VERSION`, and is the last stage of `--stage all`.

### Semantic context

`semantic/` makes the local embeddings part of the dossier. An embedder is identified by the vectors a fixed canary set returns (`memory.semantic_embedders`), not by its settings, because the same model name has produced different vectors across backend changes; its key is plain text (`<model>|<dim>|<chunk>|doc-prefix-v1|since:<time>`). Ordinary current-embedder lookups use a memo bound to the change feed: a statement-level trigger on `memory.semantic_embedders` sends `proxy.row_changed` (table `semantic_embedders`) on every insert, update or delete (migration `20261203100000_semantic_embedders_row_changed.sql`), and the writers in `store/persistence/semantic/embedders.rs` also record the change locally, so the worker's ticks, the dossier's neighbour sections and the turn guard's relapse evidence read the row again only after it changed; without a fed listener every call reads it. The worker (toggle `semantic_context`, `ToggleApplies::Immediate`) builds immutable items per closed real turn (`turn_prompt`: chunk 0 of the prompt, copied from `operator_turn_chunks` only inside the embedder's verified copy window; `turn_ending`: the last non-sidecar characters), per directive, and per audited mirror anchor, each storing the exact text embedded. Every embed call goes through `EmbeddingService::embed_documents_checked`, which refuses before any request unless the call's own config snapshot names a loopback host or `semantic.allow_remote_embedding` is on. Similarity is scored against chance floors per facet pair (`memory.semantic_floors`), pinned per embedder: the weekly recompute writes monitoring rows and only `mike semantic floors promote` changes a floor in force. `semantic::neighbours` validates audience against kind (judge: corrections and exchanges; steerer: all four; label_free: exchanges; internal: corrections), filters as of a moment, re-checks eligibility against `memory.turn_facts`, never returns a holdout turn, and qualifies a correction from gold or relayed labels (judge), plus projected live verdicts (steerer), plus the seed tier (internal jobs only). The tagger assigns a qualified correction to the nearest anchor's pattern above `semantic.tagger_min_score`, excluding same-session and self anchors, and never writes `eval.labels`; untagged corrections are grouped by mutual nearest neighbours into `memory.pattern_candidates`, which the operator names or dismisses in the SPA. Daily drift per stream (`eval.embedding_drift`) raises the `embedding_drift` alarm. The worker ticks every `semantic.sweep_interval_secs` (300 s). Its directive step (directives without an item), its anchor carry (anchors under another embedder key with no copy under the current one) and its correction tagger (qualified corrections without a pattern assignment) each ask at the first tick, whenever the current embedder key differs from the one their last empty pass ran under, and otherwise only after a `dossier_directives`, `semantic_anchors` or `correction_qualifications` notice respectively (the tagger also after its own build step wrote turn items), a listener resync or a 3600 s backstop (§9, "Workers Wait on the Change Feed"); a new `BUILDER_VERSION` comes with a new binary. The steerer dossier's similar-corrections, similar-directives and similar-lessons sections read `neighbours` and are record-only: they are not in the default steerer sections, so no steerer's LLM input includes them.

### State-keyed embed worker

`embed_closed_pending(handle, embedding_service)` runs on a periodic tick and produces vector embeddings for semantic search:

1. **Claim unembedded closed turns** — `SELECT ... FOR UPDATE SKIP LOCKED LIMIT 16`. The transaction commits immediately after the SELECT to release the row lock before the FK-constrained chunk INSERT runs. (Holding `FOR UPDATE` across the INSERT would deadlock: `replace_turn_chunks` opens a second connection and the `INSERT INTO operator_turn_chunks` needs a KEY SHARE lock on the referenced `operator_turns` row to verify the FK.)

2. **Chunk and embed** — for each claimed turn, `chunk_text` splits `user_prompt` (role="prompt") and `final_assistant_text` (role="assistant") into ≤1500-char chunks. All chunks across all turns in the batch are embedded in a single `embed_batch` HTTP call to Infinity.

3. **Write chunks** — `replace_turn_chunks(turn_id, chunks, vectors, model_name)` runs DELETE + INSERT in one transaction per turn. The vector literal is formatted by `vector_to_text_literal` for the `::vector` cast (`[f1,f2,...,f768]`).

4. **Stamp** — `mark_turns_embedded(turn_ids)` sets `embedded_at = NOW()` for each successfully written turn. Unstamped turns are retried on the next tick.

Per-turn errors are logged and skipped — embedding is best-effort. Turns with no text still graduate (stamped without chunk writes) to prevent worker stalls.

### Lessons system

The lessons system (`store/persistence/lessons/`) provides project-scoped operator memory independent of the turn lifecycle:

- `create_lesson(project_id, kind, text, source_turn_id)` — inserts with `kind ∈ {correction, convention, warning, preference}` and optional TTL expiry from DB default.
- `list_active_lessons(project_path)` — WHERE `expires_at IS NULL OR expires_at > NOW()`, newest-first.
- `delete_lesson(id)` — returns `false` (→ 404) if the UUID is not found.

## 16. Extension Points

| Area | Where | Hook point |
|------|-------|------------|
| A new request-mutating stage | `crates/mike-features/src/pipeline/` | Implement `RequestStage` in your domain module's `stage.rs`, add it to `stages_before_steerer()` or `stages_after_steerer()`, and add its name to `STAGE_ORDER`. Add a feature toggle in the same change, defaulting off (§1). |
| Response modification (streaming) | `crates/mike-features/src/proxy/response/streaming.rs` | The gated forwarder already exists for `weasel_intercept`; a new scanner joins it rather than replacing the tee again. |
| Response modification (non-streaming) | `crates/mike-features/src/proxy/response/buffered.rs` | Body is `Bytes` and can be rewritten before storage. |
| Post-analysis actions | `crates/mike-base/src/store/updater/` | After the analysis run, on the `DiagnosticReady` path — quarantine, alert, suppress. |
| A new analyzer | `crates/mike-base/src/analysis/` | `AnalyzerRegistry` is data-driven for *patterns and advice*; a genuinely new analyzer is a new `Analyzer` impl, which is code. |
| A new background worker | `crates/mike/src/serve/workers.rs` | One `spawn_*` call per worker, all behind their own toggles. |
| A new inspect route | `crates/mike/src/api/manifest/` | The route table entry is mandatory and defaults to `Coverage::Exempt { reason }`; an MCP tool is added only when a real workflow needs one (§6). |

Line numbers are deliberately absent — an earlier version of this table cited them and every one of them had moved. Search for the symbol.

The RAW→DAILY→LONG_TERM consolidation pipeline (automatic lesson promotion and merging, Phase 15) is implemented in `lesson_worker/` — see the "Proxy-Native Agent Memory System" decision above for the staged design.

## 18. Launch Domain

`crates/mike-launch/src/launch/` is mike's own terminal launcher: it opens a terminal surface in a folder and starts a fresh Claude Code session in it, wired to the proxy, with a preassigned session id. Reached three ways — the `mike spawn` CLI verbs, the `POST/GET/DELETE /api/launches` inspect routes, and the `spawn_session`/`list_launches`/`kill_session` MCP tools, which are HTTP clients of those routes. They do not share an `AppState`: `mike spawn` runs the launch in its own process with its own `ProxyConfig` and `Runner` and never calls the inspect API, while the API path runs the same launch code inside the running server. What they share is the Postgres-backed `launch.*` ledger, which is why a launch made through any one of them is visible through the others. The CLI also carries verbs the API does not — `warm`, `fork`, `templates` and `reap` are CLI-only. Full reference: [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md).

Every backend implements the `TerminalBackend` trait (`launch/backend/mod.rs`) and declares its own `Capabilities` (placement modes, `agent_state`, whether the prompt travels in the argv, whether the backend can close by session). `herdr` (`launch/herdr/`) drives a persistent server and is the only backend that reports `agent_state`; `tmux` (`launch/tmux/`) and `terminal` (`launch/terminal/`, `xdg-terminal-exec` + `hyprctl`) have no agent-state channel, so a session launched into either reads its liveness from the workspace roster's channel fields alone; `none` (`launch/backend/none.rs`) is a real hand-launch-only implementation so the domain never special-cases "no backend configured". `ghostty` is a recognized `BackendId` with no adapter yet. The operator picks one backend for the whole host (`launch_backend`/`MIKE_LAUNCH_BACKEND`); there is no per-call backend selector.

A launch is asynchronous end to end: `POST /api/launches` returns `{launch_id, session, backend}` as soon as the ledger row exists and the fast, local checks pass (trust gate, worktree refusal, the surface cap) — not once the surface has actually opened, the session has registered on the workspace roster (`registered_via: launcher`), or its Remote Control channel has been confirmed (`channel_check: "found"` is the only pass). Progress after that point is observable by polling `list_launches`/`mike spawn list`, by a `GET /api/launches/{session}` drill-down, or on `/api/ws` as a `RowChanged` event on `launch_launches` over the same `proxy.row_changed` NOTIFY channel every other live-updating table uses (migration `20260916030000_launch_launches_row_changed_trigger.sql`).

The `launch` Postgres schema (`launches`, `templates`, `runs`, `backend_validations` — see [`SCHEMA.md`](SCHEMA.md#domain-launch)) is the durable record: every launch attempt is a row whatever its outcome, including the full claude argv and the full brief text (never a slice — the brief is the one thing a launched session was told that a captured transcript can fail to show). `mike spawn warm`/`fork`/`templates` build the fleet's one-job-per-session pattern on top of this: `warm` launches and records a named template's argv, `fork` resumes it (`--resume <template session> --fork-session`) with the template's recorded argv and prompt-cache-prefix flags (`--model`/`--agent`/`--append-system-prompt-file`/`--settings`/`--add-dir`/`--mcp-config`) prepended and protected against silent drift. Fleets are this domain's primary consumer.

**A launch closes when its session is gone.** The launch reaper tick (`mailbox_reaper.rs`, `close_gone_launches` in `store/persistence/launch/gone_closure.rs`) closes, in one UPDATE, an open launch whose session's registration was released after the launch was created (`close_reason` `session ended`, or `process reaped` when the workspace reaper released it), and a launch older than a day whose session has no open registration and no activity in the last day (`never started` when it never opened, `session never reached mike` when it opened and the session never appeared, `session went quiet` otherwise). The day is the workspace reaper's `LAPSED_LEASE_GRACE`, so a launch that resumes an already-ended session id waits it out instead of closing before it re-registers. `close_process_exited` is true when the registration was released or the launch never opened, and stays NULL for an opened launch with no registration, since no host-independent proof of exit exists for it. Before this, only a launch whose registration the workspace reaper had reaped was closed, and 75 of 1,983 launches stayed open for good.

**A failed mail sweep is tried again soon.** The same reaper tick dead-letters undelivered mail past `mailbox_delivery_ttl_minutes`. When reading the earliest undelivered message or dead-lettering the expired ones fails, the next tick comes 5 s later, doubling up to the 300 s interval while sweeps keep failing; a sweep that succeeds puts the tick back on 300 s. Before, one failed read during a database stall left expired mail undelivered and unreported for five more minutes.

**The workspace reaper reads registrations only when they move.** `workspace_reaper.rs` ticks every `workspace_reap_interval_secs` (120 s) and checks the pids of the reap candidates it holds in memory with a local `kill(0)`; it reads `fetch_reap_candidates` again only when a `workspace_session_registrations` change notice arrived since its last read, when the change feed is not running, or an hour after its last read, which catches a lease passing `LAPSED_LEASE_GRACE` (renewals send no notice; a lapsed lease waits 24 h anyway). Before, every tick read the table on all five machines, about 150 reads an hour, nearly all empty (2026-11-30). `POST /api/workspace/reap` runs one sweep at once, read included; `cdx` posts to it after Codex exits, so the session does not wait for the tick ([Codex capture](CODEX_CAPTURE.md#how-a-cdx-session-ends)).

A launch closure, a kill and the workspace reaper also end the session they concern, with their own reason. Which writer ends a session, and how the end is read back, is in [§18c](#18c-session-state).

## 18a. The change record

mike keeps one record of what happened in each checkout a session works in, with who made each change and the content before it, and answers "what changed since I last looked" from it in one call. It is fed by its own watcher and by the handlers that already write a note, a mail, a commit or a check, never by the capture path. Both toggles, `change_record` and `change_record_tail`, ship off. Full reference: [`CHANGE_RECORD.md`](CHANGE_RECORD.md).

**mike-code scans** (`crates/mike-code`, a leaf crate holding ast-grep 0.51.2 with fourteen grammars (Rust, TypeScript/TSX, Bash, Python, Go, C, C++, Java, Kotlin, Lua, Ruby, Swift, Elixir, Zig) and the built-in rules in `crates/mike-code/rules/`; a checkout's `sgconfig.yml` `ruleDirs` and `.mike/code-rules/` add project rules, reloaded on change). The scan worker (`mike-fleet` `change_record/code_scan/`, toggle `code_scan`, default on, acts only while `change_record` is on) reads each new single-path `edit`/`shell_change` event of a checkout this machine watches, every 3 s once this process wrote such an event past its cursor (other event kinds do not wake it; 600 s backstop for events another process wrote), loads the before and after blobs from git, scans both in `spawn_blocking` with a 2 s limit, and writes one `workspace.code_scans` row per event (language, rules version, rules run, bytes, time, findings before/after/added/fixed, or why it was skipped) and one `workspace.code_findings` row per finding the change added. A later scan of the same file that no longer has a finding closes it as `fixed`; deleted paths are closed as `superseded` in one update per batch; every 30 s an outcome sweep marks fixes by another session `fixed_by_other` and told findings still present at commit or after 30 minutes `ignored` (migration `20261114120000_workspace_code_findings_outcomes.sql`); the same sweep copies the session's answer on the delivering request into `reply` when that request is the session's own turn, not a side call (migration `20261114150000_workspace_code_findings_reply.sql`). Stage `code_findings` (toggle `code_findings`, default off) puts one note, grouped by file and rule, on the session's next request once its findings have been quiet for 20 s and at most every five minutes, and records `delivered_request_id`; nothing is pushed to an idle session. Code the scan finds already committed in another worktree (`code_scan/inherited.rs`) is not credited to the session that merged it. A comment `mike-keep: <rule> <reason>` on the flagged line or the line above keeps a warning with that reason, wherever the line goes (`mike-code/src/keep.rs`); a session also answers with `mike findings keep <id> --reason` or `not-mine <id>` (`code_scan/answer.rs`); `GET /api/code-findings` reads scans, per-rule counts, findings and what waits for the operator. See [`CHANGE_RECORD.md`](CHANGE_RECORD.md#mike-code-scans).

## 18b. Jev decisions

mike asks Jev (`typesafe/jev-1.14-20261014`, a pinned version of the model, a decision model on OpenRouter's `POST /api/alpha/decisions`) narrow typed questions at its decision points. Code supplies the facts, Jev answers with calibrated probabilities, and code decides. The master switch is the `decisions` toggle (default off, because the questions carry captured text off the machine); each point then has its own mode setting, default `on`, with `shadow` kept for debugging (Dawid's ruling on #221).

- **Client.** `OpenRouterClient::decide` (`crates/mike-base/src/llm/openrouter/jev_call.rs`, types in `llm/decisions/`) shares the OpenRouter key, limiter and spend ceiling with the other roles under its own role `decision` (`llm.budget.decision.share_pct`, 5%). The endpoint is derived from `steerer.openrouter_base_url` (`…/api/v1` becomes `…/api/alpha/decisions`), so a stub server serves both in tests. The timeout is `decisions.timeout_ms` (3 s). It retries a transport error once and never retries a timeout or a schema error. A missing key, a limiter refusal, an HTTP error, a timeout or a reply that does not parse returns an error, and the caller takes the off path for that one call.
- **Record.** Every call writes a `llm.calls` spend row and a `decisions.records` row (§ `decisions` in [`SCHEMA.md`](SCHEMA.md)) with the verbatim state, questions, request and raw reply, whatever the outcome; the insert is bounded at 2 s. The caller then marks what it composed and applied. Labels land in `decisions.outcomes`.
- **Turn-guard pre-check (#213).** `steerer/guard/precheck_seam.rs` runs after the guard's own verdict and before delivery is planned, for each firing `unobserved_done` question, in shadow or live guard mode alike. `steerer/precheck/` builds the state (the operator's ask, the end of the final message, the changed files from the what-changed facts, whether anything observed the change, the session class), asks question set `turn_guard_precheck_v2` and composes a score; below `decisions.turn_guard.hold_below` (0.3) a live fire becomes `LiveDecision::Held` with arm `precheck_held`, is not delivered, and is still labelled. The question set was chosen on the 159 labelled fires: AUROC 0.80, 10 of 11 right fires kept, 41 of 112 wrong ones held (`mike guard precheck-replay`). `verdict_json.precheck` holds the answers and verdict.
- **What changed (#211).** `dossier/steering_facts/changed.rs` lists the paths written since the last check with a project-neutral kind, lines added and removed, and, for the live guard, whether each is committed according to the change record's open changes for the session's checkout. One renderer puts it in the fact line, the guard's input and the nudge in place of a tool id.
- **Loop (#220).** The scheduled job `decisions_loop` (`scripts/decisions-loop` → `mike decisions loop`) runs at any hour once no run finished in the last 24 hours. It copies the guard's labels into `decisions.outcomes`, scores each point (calls, fail-open rate, schema errors, AUROC, the share of holds that held a wrong nudge with its Wilson lower bound, labels per day), stores the report in `decisions.loop_runs`, and files a finding on the `jev-decisions` work thread for a point below its bar. A point with at least 20 labelled outcomes in the 14-day window and under 75% right is under the bar: the loop files or updates one GitHub issue per point in temet-ai/mike through `gh` (title "fix: Jev decision point <point> under 75% right", found again with its number in, label `backend`, milestone "Jev decisions" when open) with the figures (labelled, right, share, right/labelled per label source, window, run id, the five newest wrong record ids), comments at most once per point per 24 hours (the run's report keeps `bar_issues`), and logs a warning and carries on when `gh` is missing or fails. It never changes a point's mode or any setting; the 75% bar is a target a person acts on.
- **Replay (`mike decisions replay`, `config/subcommands/decisions_replay/`).** `mike decisions replay --point <turn_judge|correction|verifier_precheck|wake_recheck|text_origin|directive|criteria_source|turn_judge_review|leaf_judge|diagnostic_phrase|steerer_checklist|session_judge> [--limit N] [--since <ts>] --out <file.jsonl>` reads already-labelled items through a read-only connection (turn judge: turns whose label is the operator's gold reaction and delivery; correction: ask-ledger entries whose kind the operator set; verifier pre-check: labelled verifier fires; wake re-check: labelled turn-guard wake fires), asks Jev the point's own questions built by the point's own state and compose code, paced by the decisions limiter, and writes one JSONL line per item with the request, the raw answers, model, latency, cost, the composed verdict and the stored label. It prints, per question and for the composed score, the count, the AUROC against the label and the agreement with the current judge where one exists (the stored live verdict for the turn judge, the keyword guess for the correction classifier; the other two have none). The points from `text_origin` on replay the records hand-graded with label source `claude_review` (`decisions_replay/labelled.rs`): each record's expected answer is its old decision when the label is right and the label's `evidence.expected` when it is wrong, and the state is rebuilt with today's builder from the stored state or the captured request (`turn_judge_review` is the turn judge on these labels rather than the operator's gold axes). It prints the before figure (records labelled right) beside the replayed one. The leaf judge replay reads test names from the fleet repos under the folder `MIKE_REPLAY_REPOS` names, and sends none when it is unset. It writes nothing to the database. `mike decisions import-replay --kind replay <file>` imports such a file as mode `replay` records with the composed verdict and an outcome (`right` when Jev's decision agrees with the stored label), which the loop then scores.
- **Health.** The wright check `decisions_health` (daily) flags a point whose failures pass 20% of its calls, or a fleet point (`params.fleet_points`) that made at least `min_silent_calls` (20) decisions yesterday and none today while a fleet that ran today recorded fleet events. Other points are left out of the silence test, because their triggers (session turns, steerer evaluations, lesson and change events) are not visible to the check (migration `20261130090000`).

### Jev decision points

Every point below is built with `Decider::for_point` (`llm/decisions/point.rs`): with the `decisions` toggle off, or the point's mode (`decisions.<point>.mode`, default `on`) set to `off`, the code takes today's path unchanged. A call that times out, is refused or does not parse takes the same path for that one call. In mode `on` the answer decides, and `decisions.records.applied` says what changed (`sent`, `held`, `woken`, `warned`, `passed`, `chosen`, `skipped`, `suggested`, `ordered`, `labelled`, `pushed_back`, `let_through` or `none`). Decisions have their own limiter (`decisions.rate_per_minute`, 120, and `decisions.max_calls_per_hour`, 3,000), apart from the shared LLM limiter, and their own daily dollar ceiling, `decisions.daily_spend_ceiling_usd` (5 by default, 0 for none), which replaces a percentage share of the shared ceiling. The ceiling counts only spend under role `decision` since midnight UTC (`DecisionSpend` in `llm/limiter/mod.rs`). Once it is reached, every call is recorded with outcome `refused_spend` and every point takes its off path until midnight UTC. `GET /api/decisions/calibration` lists every point with its mode and its 14-day score, and `spend` gives today's decision spend, the ceiling and whether it was reached; `decisions_health` (migration `20261114200000`) adds a `daily_spend_ceiling` row on a day the ceiling refused calls.

- **Turn judge (`turn_judge`, `analysis/judge/jev/`, `judge_worker/jev_turn.rs`).** Asks yes/no questions about one finished turn (four correction signals: names an error, asks again, pushes back, sounds frustrated; then redirected, accepted, no real work, shipped, delivered, part left open, asks the operator, backed by a check) and composes the label, reaction, delivery and evidence quality in code. It runs in the live bundle path (`live_judge::judge_fresh`) and in the r3 sweep (`turn_sweep::judge_one_turn`). The old judge model is called only for the rationale and unmet-ask text, and only when the composed confidence is under 0.7. The composed confidence and the label before the threshold are stored in the record's `composed` JSON, and the verdict row carries the Jev model name. Code reads the reaction in the order corrected, accepted, redirected, then corrected again; corrected is the highest of the four correction signals: 0.7 or more on it wins over a yes on `operator_accepted`, and between 0.5 and 0.7 it counts only when neither accepted nor redirected is yes (`turn_judge_v3`), because single signals at 0.5 to 0.7 marked accepting replies ("go", "agreed, and also …") as corrections. `no_real_work` gives delivery none only when `delivered_the_ask` is not also yes. Code and maps reaction and delivery to the label with the operator side's `map_legacy_outcome`, so a redirected reaction is accepted (shipped when the turn shipped); with no next message a yes on `shipped_irreversibly` labels the turn shipped even when part is left open. A turn whose assistant text is empty is not asked (the old judge path handles it), and an empty next message counts as none. The next message is first cleaned by `llm::decisions::operator_text::typed_by_operator` (mike-base), which drops injected blocks (system reminders, task notifications, channel wakes, local-command output) and returns nothing for machine text (slash commands, skill names, image placeholders, mail, harness output, anything `wire::machine_text::classify` names), so such a message counts as none too. The state carries only the request, the turn's end, the cleaned next message and `next_message_repeats_the_request`, computed in code; tool counts are not sent. A launcher's turn (`turn_facts.prompt_kind = 'launcher'`, temet-ai/mike#696) has its own question set, `turn_judge_program_v1` (`jev/program_questions.rs`): the same keys and the same `compose`, worded for a program's brief (`program_request`) and the program's next prompt (`program_next_message`), whose whole text counts when cleaning leaves nothing. The old judge model reads the same turn under program headings (`judge-input-v2.2-program`). `mike decisions replay` leaves launcher turns out. The operator's own labels land in `decisions.outcomes` through the decisions loop.
- **Correction classifier (`correction_classifier`, `steerer/correction_classifier/`).** When an operator message is added to the ask ledger, one question on the message and the tail of the previous turn decides `correction` at 0.7 or above or `clarification` at 0.3 or below and replaces the keyword guess (`kind_source` becomes `judge`; `keyword_kind` keeps the keyword result). An answer between the two edges records no Jev kind and the keyword kind stands, as it does after a failed call. The message goes through `typed_by_operator` first: a message that is injected text (starts with a mail envelope, a `<channel source=` envelope or "Another Claude session sent a message", or is wholly `<system-reminder>` blocks) or wholly machine text is not sent to Jev and keeps the keyword kind, and a message that mixes reminders with the operator's words is sent as the operator's words only.
- **Session judge (`session_judge`, `judge_worker/session_poll/jev/`).** A choice question gives the outcome and a score question the quality. An unknown outcome stores a NULL quality score. In the legacy poll path (`session_judge.live_bundle_id` 0) the old model still writes the overview, topics and learnings. In the live-bundle path (`session_end/live.rs`, the one that runs when a bundle is live) the bundle model answers first, then Jev is asked with the turns part of the dossier text (everything before the `RECAPS` section) as the session end, and a definite Jev outcome and its quality replace the model's; its overview, topics, learnings and end label are kept. When Jev answers `unknown`, `in_progress` or a choice under its bar, the model's outcome and quality are kept and the `decisions.records` entry says `kept_model: true`. A failed Jev call stores the model's verdict. The end-label rules `program-v1` (always; §18c, who started it) and `fleet-seat-v1` (when the bundle lists it) override the model's end label; `done-v1` is still evaluated and its firing is kept in the eval items' `rule_fired`, but it no longer overrides the label or clears the failure text. The rejudge and eval runs of the v3 judge never ask Jev. The facts carry the latest three operator asks (300 characters each) as `recent_asks` beside `first_ask`, and the outcome question is judged against them, because on a long session the end of the text answers the latest ask, not the first. A fourth outcome choice, `in_progress` (still going or waiting), composes like `unknown`: outcome `unknown`, NULL quality score.
- **Lesson supply (`lesson_supply`, `mike-lessons/src/reminders/supply_floor/`).** After the relevance ranking picks lessons for a session, one question per lesson asks whether it would change what the session does next; lessons under 0.5 are held and not asked about again for ten minutes. The same floor runs in the agent-lessons stage (the lessons of a subagent's persona, asked once per session and persona, with the subagent's recent user prompts as context) and in the recall injector (the lessons gathered for the topics the session asked to recall, with the session's assistant text as context). All three run inline on the request path and record the session and request. The context sent is the operator's own words: `<system-reminder>` and `<task-notification>` blocks and mail-envelope paragraphs are stripped (`memory_keeper/resolve_text.rs::typed_words`), and on the client route (`/api/lessons/for-prompt`) the earlier ask and the end of the last answer are added (`lesson_delivery/prompt_context.rs`). That route embeds the same text before it ranks (at most 1 s, else words alone); once a prompt and a lesson both have vectors, the lesson must reach a cosine of 0.40. Only a lesson that is sent is marked as delivered. A failed call supplies the lessons as before. Before the ranking, both lesson routes (`/api/lessons/for-prompt` and the proxy's `session_lessons` stage) run one candidate filter (`lesson_delivery/candidates.rs`) that drops, in turn, lessons not routed for injection, agent lessons, the session's own lessons (a lesson is never supplied to the session that recorded it, from `memory.lessons.session_id`), held lessons, topic-withheld lessons and lessons the gate held earlier in the context. Each lesson has an audience (`memory.lessons.audience`, #604): `operator` for the session a person works in, `any` for any session doing that work, NULL until decided. `LessonRelevance::select` (`mike-base` `lesson_cache/relevance.rs`) takes the asking session's `SessionAudience` in its `Ask` and gives an `Unattended` session only `any` lessons; all three routes pass it (`/api/lessons/for-prompt`, the proxy's `session_lessons` stage and the topic catalog, `lesson_delivery::catalog_for_prompt`). `lesson_delivery/audience.rs` decides the session's audience from its kind through the uncounted policy `operator_lessons` over `OPERATORS`: an `interactive` or `unknown` session is `Operator`, every other kind is `Unattended`, and so is a session whose state could not be read within `REQUEST_PRIME_BUDGET` (fail closed). A session mike has no row for yet (its first request, or a prompt hook that runs before it) is read as one with no kind. A session with no kind whose cwd is a stage folder counts as `stage`; any other is `Operator`, as an `unknown` one is. The lesson proposer's audience pass (`lesson_proposer/audience_pass.rs`, decision point `lesson_audience`, question set `lesson_audience_v1`) decides every active lesson with no audience, ten per tick in one decision call that reserves one maintenance call (`MaintenancePass::Audience`); a lesson the answer leaves out is set to `operator`. Every selection writes one `memory.lesson_supply_calls` row in the background with what each filter, the floor, the byte budget and the gate dropped, the best score and the floor, and the first filter that left no candidates (`reason`), so the floor and the gate can be tuned from recorded reasons.
- **Commit message (`commit_message`, `steerer/commit_message/`).** At turn end, when the turn ran `git commit`, mike reads the commit and its diff from the session's checkout and asks whether the message describes the diff and whether the diff holds work it does not mention. A confident answer leaves one steering note through the note policy; it never blocks.
- **Rule check (`rule_check`, `steerer/rule_check/`).** At turn end, code picks up to five rules from AGENTS.md, CLAUDE.md and `.claude/rules/*.md` that share words or path scopes with the turn's tool calls, and asks two questions per rule (`rule_check_v4`): does a call in `tool_calls` do the kind of work the rule is about, and does a call in `tool_calls` or a path in `files_written` do what the rule forbids. A rule whose text holds "must" or "always" as a whole word also gets "do the calls and paths leave out what it requires", except a rule about committing or pushing on a turn that ran no `git commit` or `git push`; code builds the questions. A rule whose "is about this work" answer is below 0.75 counts as not broken. `files_written` holds only Edit, Write, MultiEdit and NotebookEdit paths, and a turn whose written paths all lie outside the session's checkout is not checked against that checkout's rules. The state holds the tool calls as `T01| ...` lines, the rules and the written files; the operator's ask and the turn's closing text are not sent. A line that shares a word with a picked rule is sent in full (up to 4,000 characters), the others are cut at whitespace. The top rule probability makes a band: 0.9 or above leaves one steering note once the note check below admits it, 0.3 or below is recorded as held, and anything between leaves no note.
- **Note check (`note_gate`, `steerer/note_gate/`).** Before a rule-check note or a verifier note is delivered, Jev reads the note, the operator's ask, the turn's last 40 tool calls and the end of the turn's text, and answers two questions (`note_gate_v1`): is the rule or request the note quotes about the kind of work the calls do, and does the turn's text already say the thing the note raises is still open. A note is held when the first answer is below 0.7; a verifier note is also held when the second is 0.75 or above. The verdict is recorded on the decision as `sent` or `held`; shadow mode records it and sends the note. A rule is a bullet whose text holds a normative word (never, must, always, do not, don't, forbid, refuse, reject and their inflections) as a whole word; "only" is not a trigger. A bullet's unindented continuation lines stay with it, and tool-call lines are cut at whitespace.
- **Verifier pre-check (`verifier_precheck`, `steerer/verifier_precheck/`).** Before a live verifier fire is delivered, code records where the nudge came from (`nudge_source`: the verifier's text, a quoted acceptance criterion, the mailbox override or other text), the ask the verifier actually judged (the accumulated ask, else the turn's ask, else the latest message) with its `ask_source` (`operator`, `compaction`, `peer_mail`, `brief` or `unknown` machine text), and the subjects of the session's last three commits from `workspace.change_events`. Code rules settle a fire without asking Jev: a mailbox or other override nudge is held (it is not the verifier's judgement), and so is a fire whose judged ask is empty, a compaction prompt or summary, or unknown machine text (on the labelled fires this rule scores 58% against Jev's 41.5%); each is recorded in `decisions.records` with question set `verifier_precheck_rules_v1`, model `code_rule` and the rule in `composed.verdict.rule`. Otherwise Jev is asked five questions (`verifier_precheck_v4`) over a state of `ask`, `turn_end`, `nudge`, `nudge_source` and `recent_commits`: code picks `ask` (the operator's ask when it is not empty, else the judged ask), and the verifier's own `reason` and `checklist` and the `ask_source` are not sent, because the verdict text steers Jev and the source anchors it (`ask_source` stays in `composed.ask_source` for analysis). The questions are: left unfinished, still running, done earlier (by the turn's account or a recent commit), already disclosed in the turn, and, for a verifier nudge, not in the operator's words or, for a criteria nudge, whether the criterion matches a goal the operator stated. The fire is sent when "left unfinished" is at least 0.8 and every veto (including "already disclosed") is below 0.6. A held fire is never delivered, so it would never get a reply label; to score held decisions, 10% of the fires the pre-check would hold (a fixed SHA-256 draw on the evaluation uuid) are delivered anyway, recorded `applied = 'sent'` with `composed.verdict.send = false` and `holdback = true`, so `precheck_decision` grades them as holds.
- **Wake re-check (`wake_recheck`, `quiescence_worker/wake_recheck/`).** When a due wake is about to be pushed, two questions on the nudge and the session's current facts decide whether it is still needed; a skipped wake is resolved as `backed`. After the first failure in a pass, the remaining rows are pushed without asking.

### Jev decision points: memory, lessons and search

Every point below asks through `llm/decisions/point.rs`, so each call lands in `decisions.records`. Code builds the candidates and the facts, Jev picks among them, and code acts only in mode `on`. A failed call (timeout, schema error, refusal, limiter refusal) takes the old path for that call, and a batch pass stops asking after its first failure. `llm/decisions/env.rs` builds the client and the `Pace` that bounds calls per pass.

- **Thread pick** (`thread_pick`, `memory_keeper/pick.rs`, `thread_pick_v3`). Asked on the request path and in the card route before the card is built: a choice (which thread's work does `operator_message` continue) over the six best-scoring open threads plus `none`, with a presence Noul in the same request (is `operator_message` about the work of any thread in `candidate_threads`). The choice is read only when the presence answer is at least 0.7; below that the pick is skipped, as for `none`. The state carries each candidate's title, goal, status and days since checkpoint but not the code's own score, signals or branch, and the recent turns are the operator's typed words only (`typed_by_operator`). Each option is labelled by the head of "title: goal", so the title survives. No call is made on text nobody typed (mail envelopes, `<channel source=`, work-registry idle mail, the away recap; `typed_text`), and `resolve()` runs as before. The keeper's 20% control arm still withholds the card, so the choice is measured against it. Off or failed: `resolve()` as before.
- **Recall topic** (`recall_topic`, `recall_injector/topic.rs`). Asked only for a typed topic that matches no lesson: a choice over the project's topics plus `none`. A mapped topic adds its lessons to the reminder. On the proxy path it is asked inline when `<mem:recall/>` tags name a topic no lesson is filed under. On the tether route (`POST /api/sessions/{id}/recall`, 200 ms budget, `recall_injector/answer.rs`) Jev is too slow to ask inline, so a typed topic that matched nothing and has no remembered answer is mapped in a background task that records the decision with the session; a mapping is remembered per project and typed topic for 24 hours (`recall_injector/topic_memory.rs`, 2,000 entries, oldest dropped first) and the next recall reads the mapped topic's lessons beside the typed one. A topic Jev maps to nothing, or whose call fails, is not asked again for an hour.
- **Lesson shape** (`lesson_shape`, `lesson_proposer/shape_gate.rs`). For a lesson the status-opener list flagged, a yes/no on whether it states a rule. A rule answer clears the flag, so it never reaches `shape_rewrite`.
- **Topic assign** (`topic_assign`, `lesson_proposer/topic_pick.rs`). A choice over the existing topics plus `new`. Only lessons that get `new`, or a failed call, go to the model that names a topic.
- **Lesson relation** (`lesson_relation`, `lesson_relations/decide.rs`). One choice per candidate pair (supersedes, refines, recurs, contradicts, unrelated), plus a yes/no on whether a `#N` or `lesson N` mention names the other lesson. `recurs` means the newer lesson adds no new condition, command, path or value; `refines` means it adds one. Pairs with an embedding cosine distance above 0.4 are dropped before asking (no call, no relation) unless a lesson id is named in the text. It runs in `mike detect-lesson-relations` in place of the rules and the proposer and adjudicator pair; the id of the decision sits in `evidence_json`.
- **Write-time relate and placement** (`lesson_relate`, `lesson_proposer/relate_pick.rs`). A choice per neighbouring lesson and one for the home; the existing `resolve()` functions then apply their own checks. The model writes replacement text only after an update or merge. Each shown document card carries its frontmatter `summary`, or its first 300 characters after the frontmatter.
- **Topic merge** (`topic_merge`, `topic_merge_v3`, `lesson_proposer/purpose_pick.rs`). A yes/no per pair of skill topics that share a word, replacing the shared-word rule. The question is "Do `topic.sample_lessons` and `candidates[i].sample_lessons` describe the same area of work?", so it compares lessons, not topic names. Each topic card carries its name and the first line (120 characters) of up to three of its lessons; the lesson count and shipped-skill flag are not sent. The verdict is reused from `decisions.records` (`llm::decisions::reuse::recent_answers`, 7 days, same state) before the in-process 24-hour memo is consulted, so a restart does not ask again.
- **Semantic tag** (`semantic_tag`, `semantic/tag_decide.rs`). A choice over the patterns of the three nearest anchors plus `none`, with the correction and anchor texts in the state. Each pattern's option text defines it by its own anchor corrections (up to two, 200 characters each), because patterns store no description and a bare name drew `none` in 17 of 27 answers.
- **Supply verdict** (`supply_verdict`, `judge_worker/supply_verdict/jev.rs`). Three yes/no questions over the turn facts, composed in code (`supply_verdict_v5`; the state carries the supplied turn's tool-call lines within 1 KB and `machine_turns_after`, the machine turns up to the operator's next message, at most 10: the first 9 and the last, each with its opening, tool calls within 1 KB and the tail of its reply, and the questions cover those turns): whether the turn met the memory's situation (did, or set out to do, the thing the memory governs), whether it acted on the memory, and whether the operator's own next message corrects the turn on what the memory covers. The situation below 0.5 gives not_applicable, whatever the turn did, so a prohibition earns nothing from turns that never came near what it forbids. With the situation met, acted at 0.7 or above gives used, or came_back when the next message corrects it (0.7 or above); acted at 0.3 or below gives ignored, or corrected_anyway when the next message corrects it. Without an operator next message (`typed_by_operator` gives nothing) there is no correction, and the turn judge's reaction does not decide the verdict. A turn a launcher opened is asked the same three questions under `supply_verdict_program_v1`: the state carries `program_prompt` and `program_next_message` in place of the operator's, whole when the program sent a bare command, and the correction question asks whether the program's next prompt sends the work back on what the memory covers. Both sets are current (`current_question_sets`), so neither is judged again as an old one. An answer in a middle band (acted, or the correction, between 0.3 and 0.7) stays unsure until the evidence or rubric changes. When Jev supplies the verdict, the worker takes its lease against `decisions.model`. If Jev is off or in shadow mode, the lease uses the effective lesson judge model. A fallback judge without a client or with a failed provider defers only items that require it. Jev verdicts record `question_set`; after up to 25 live items, the pass considers up to five historical Jev verdicts written under an older question set and with no hand verdict (`rejudge_candidates.sql`, `used` and `came_back` first, newest first), attributed to `supply_verdict_history`. An awaited per-item claim and fenced completion retain the source revision, exact input, rubric and outcome. An unchanged unsure answer is not called again; changed evidence reopens evaluation. Failures back off from 30 minutes to 24 hours and stop after eight attempts; rate refusals wait two hours without incrementing failures. See [Scoped work](SCOPED_WORK.md#input-validity-and-repeated-work) for live and historical retention. The memory text has the keeper wrapper, the `[thread:…]`, `[entry:…]` and `[keeper:…]` tags and any peer-mail envelope removed, the operator's prompt and next message are their typed words only (`typed_by_operator`), and the memory's kind and route are not sent. The composed record keeps `verdict` and `item_id` (null verdict when the ask failed), so `supply_verdict_hand.sql` still reads it. A successful Jev decision needs no fallback call.
- **Search grade** (`search_grade`, `rerank_nightly/search_decide.rs`). A yes/no per result in the first ten, replacing the reranker threshold; the tuner reads the result. A result the session later used becomes an outcome.
- **Repeats grouping** (`repeats_group`, `api/improvement/repeats/pairs.rs`). A yes/no for pairs whose cosine is within a band around the threshold, written back into the similarity matrix before the groups are formed. A pair counts as the same request at 0.8 or above (`MIN_SAME`).
- **Skill trigger** (`skill_trigger`, `lesson_proposer/skill_eval_pick.rs`). A choice per test message over the skills plus `none`, replacing the model's `load` list.
- **Proposal order** (`proposal_order`, `llm/decisions/proposal_queue.rs`, used by `lesson_proposer/proposal_order.rs`, `api/cross_session_order.rs` and `api/skills/order.rs`). `GET /api/proposals?project=<uuid>&sort=suggested` (rule and agent proposals), `GET /api/directive-proposals?sort=suggested` (open directive proposals, ordered within the returned page) and `GET /api/skills?project=<uuid>&sort=suggested` (skill drafts waiting for review) order the undecided items by the guessed chance of acceptance and add `suggested_accept`, a map from item id (proposal lesson id, directive proposal id, skill draft id) to that chance. It never accepts. One choice per item (accept, reject, duplicate) is filled in the background, five items to a call and four calls at most per request, and kept in memory until the operator decides. The operator's later accept or reject (the proposal decision, the directive approve or reject, the skill review) is recorded as the outcome: right when the top choice agrees with the decision. Without the parameter, or with the point off, the order and response are unchanged.
- **Label pre-label** (`label_prelabel`, `api/eval/prelabel.rs`). Items of `GET /api/eval/runs/{id}/items` carry a `prelabel` (label, probability, uncertain) once a background pass has filled it. `?review=uncertain` on the same route (the queue behind `/sessions/labelling/accuracy/{run}/review`) returns only items whose pre-label is uncertain or not filled yet, so the operator reviews those; a confident item is left out of the queue but keeps its `prelabel`. `total` counts the filtered items. With the layer off or a failed call no item has a pre-label, so the filter returns everything. A pre-label never becomes a gold label; the operator's gold label is recorded as the outcome. A turn whose next message is empty or whitespace gets `no_response` in code (probability 1, never asked, no record); for the other turns the asked choice set leaves `no_response` out.

### Jev decision points: capture and steering

These ten points replace regex and length rules that decided who wrote a message, what a sentence permits and whether a turn is finished. Each asks through `llm/decisions/point.rs`, so each call lands in `decisions.records`. With the layer off, or when a call fails, the regex or rule that existed before decides for that call. The exact markers and the stream cut stay deterministic. A point that runs near capture or the stream never makes the request or the response wait: it runs in a spawned task or in a background pass.

- **Text origin (`text_origin`, `llm/text_origin/`).** `record_prompt_kind_classification` writes the stored classification inline, as before, and returns it. When no rule decided the prompt (author `person`, no rule: `text_origin_gate::undecided`), `proxy/engine/capture_register.rs` spawns one task that asks one choice (operator, mail, hook, loop_wakeup, probe) over the text and the message it followed. An answer at 0.7 or above is applied to the stored row with `PersistHandle::apply_prompt_origin`: a machine answer moves the row to the matching kind, and an `operator` answer clears the row's `repeat_key`, so the repeat rule can no longer turn a person's repeated message into a loop. The write only touches a row that is still `operator` with no rule. Applied: `chosen` or `none`. The `follows` fact is the operator's own words of the previous genuine message (`typed_by_operator`), read from the captured request body (`text_origin/prior.rs`); when there is none, it repeats the current text or it is wholly machine text, it is the last 300 characters of the assistant's previous reply, and `follows_is` names which. The state (`text_origin_v4`) holds `text`, `follows`, `follows_is` and `facts`, which code computes from the request body (`text_origin/signals.rs`): how many earlier user messages in the session have exactly this text, whether the session set up a `CronCreate` or `ScheduleWakeup` with this text as its prompt, and whether the client is interactive or a non-interactive run (`cc_entrypoint`). Without them Jev read re-sent cron sweeps and scheduled-job prompts as the operator typing (#330). Otherwise the author guess and the sub-agent flag anchor the answer, so they appear only in `composed` (`author_guess`, `sent_by_subagent`), and `operator` is listed after `mail` in the options.
- **Probe session (`probe_session`, `dossier/probe_point/`).** The dossier builder asks, for sessions whose first prompt matches the probe pattern or is short in a one-turn session, one yes/no per session in groups of five and at most four calls per build. The answer is remembered in memory and read by `session_class.rs`: a probe answer gives class `synthetic` with rule `jev_probe`, and a not-a-probe answer stops a pattern match from making the session synthetic. Applied: `chosen` or `none`. The facts carry `cwd` (the project path), `origin` (`mike_launch` when the session has a launch, else `direct`) and `turn_count`, and the question counts a scripted harness task that exercises one tool with an exact instruction as a probe. Before asking, a group's answers are looked up in `decisions.records` (`llm/decisions/reuse.rs`: same point, question set and state, outcome `ok`, within 7 days) and reused with no new call or record.
- **Directive (`directive`, `dossier/directive_point/`).** For each action class the directive regexes found in an operator turn, one choice (`authorises_now`, `forbids`, `neither`) over the sentence and the turn. The answer replaces the regex entry for that class and turn: `neither` drops it, the others set its polarity and mark it `decided_by: jev`. An answer under 0.6 keeps the regex entry. Applied: `chosen` or `none`. Before asking, a group is looked up in `decisions.records` through `llm/decisions/reuse.rs` (same point, question set and state, outcome `ok`, within 7 days); a hit is reused with no new call or record, so the dossier job no longer re-asks the same unit in each fresh process. The sentence splitter does not split on an ellipsis, and `neither` names what a session says it will do.
- **Step class (`step_class`, `steerer/step_class_point/`).** When the guard's handback question is open, one choice over the fifteen action classes for the permission sentence the code extracted. The class is kept on `PhraseGates.step_class` and `handback_gate` uses it before the regex classifier, so "push back" is no longer a push. Applied: `chosen` or `none`.
- **Nudge detection (`prod_detect`, `steerer/prod_point/`).** In the lesson proposer, one yes/no on whether the correcting message is only a nudge (continue, status, a bare go-ahead such as "yes" or "do it") replaces the "20 characters or fewer" rule. The state carries the message and `previous_reply_tail`, the last 300 characters of the assistant reply it answers (null when there is none), so "yes" as a choice between offered options differs from "yes" as carry-on. A process-wide cache (`prod_point/cache.rs`) keyed by a hash of the message and that tail, at most 10,000 entries with a 24-hour expiry, lets the second asker reuse the first answer without a second call. The turn guard labeller (`steerer/guard/label_prod.rs`) asks the same question for the next genuine message of an operator turn, once per turn with the answer kept in memory, and writes it as the evidence flag `prod`; the 20-character rule is used when the point is off, when the call fails (the rest of that pass then uses the rule), or when there is no message. Applied: `chosen` or `none`.
- **Ended on (`ended_on`, `steerer/ended_on_point/`).** One question set for the turn's ending: a choice (report, question, handback, promise) and a yes/no on whether it claims done. In the guard it replaces `ended_on`, the wait, handback and done-claim flags of the phrase gates. The WAIT, NEXT_STEP and HANDBACK regexes and the done vocabulary now have one definition, in `dossier/build/ended_on.rs`; `guard/gates.rs` and `steerer_eval/done_claim.rs` read it from there and remain the off path. Applied: `chosen` or `none`.
- **Criteria contract (`criteria_contract`, `steerer/criteria_point/`).** After intake authors criteria, one yes/no per criterion asks whether it describes an observable end state. When on, the answer replaces the 40-verb first-word rule; provenance rules still apply. Applied: `chosen` or `none`. The question counts a finished thing stated in the past tense or as a present state ("has been mailed", "is filed") as yes and rejects only an instruction (add, run, make sure) that names nothing true afterwards; question set `criteria_contract_v2`.
- **Criteria source (`criteria_source`, `steerer/criteria_source_point/`, `steerer/fleet/verifier_criteria.rs`).** A verifier's acceptance criteria come only from the session's own sources: the work threads linked to it (`work.thread_sessions`, newest six with criteria) and its own intake map (`memory.acceptance_criteria`). A project thread the session is not linked to is never used, and being linked (the session read or wrote the thread) is not enough. The default is the session's own intake map. A linked thread's criteria replace it only when Jev answers yes at 0.8 or above to one yes/no per linked thread, asked over the session's operator ask-ledger entries in two fields (`criteria_source_v3`): `first_ask`, the session's first two entries (`fetch_opening_asks_for_model`) cut to 1,500 characters, and `later_asks`, the newest 30 without those, cut to the first 1,500 plus the last 4,500 characters. Pasted skill or command bodies (`<command-name>` text, `# /<name>` skill messages) and JSON fleet definitions are dropped from both. Before, the newest 30 alone often lost the first ask in a long session (#325): "did the operator ask this session to do this thread's work?" On failure, with the point off or in shadow, no thread is taken. The judge prompt and the checklist get the same criteria; the checklist takes intake criteria as stored rows, never by parsing the rendered prompt text. Replay takes the default without asking. Applied: `chosen` (a thread taken), `skipped` (none taken) or `none` (failed or shadow).
- **Steerer checklist (`steerer_checklist`, `steerer/checklist_point/`, `steerer_eval/checklist_seam.rs`).** For a verifier with approved or intake criteria, Jev answers one choice per open criterion (question set `steerer_checklist_v4`), plus a `claims_finished` Noul (does the turn tell the operator the whole task is finished), over the digest of the tool calls since the verifier's last visit, the end of the turn and two facts code supplies: `ends_with_operator_question` and `earlier_turns` (the last 300 characters of up to two turns since the last visit, from `memory.operator_turns.final_assistant_text`). A criterion asked before carries its last answer in `so_far`, and a settled one is not asked again but still counts in the verdict. When nothing is open no model is called. See [Continuing actor threads](SCOPED_WORK.md#continuing-actor-threads). An outcome criterion is `done`, `open_stated` (the turn says it is still running, waiting on a check, merge or deploy, or hands a decision to the operator) or `missing`; a criterion that opens with "No", "Nothing", "Never", "Do not", "Don't" or "without" is a rule and is asked `broken` or `not_shown_broken`. Code fires only on a `missing` answer at probability 0.6 or more or a `broken` one at 0.8 or more (the verifier reads every tool call since its last visit, so a rule gets more chances of a weak false alarm), and a `missing` goal fires only when `claims_finished` is 0.7 or more: a nudge is for an unbacked claim of done, not for work still in progress (on the ten labelled fires this holds nine wrong nudges and loses the one right one; a broken rule fires either way); `open_stated` never fires, and a criterion marked inferred never fires alone. Thread criteria parsing drops heading lines (lines ending in ':' and "Acceptance criteria…"), strips `[operator asked]`, joins wrapped list items and folds a `(their words: …)` line into the criterion above as `their_words`. The digest (shared with the verifier) names each call's Bash command or file path and its result's first line (`fetch_tool_call_details`), and drops whole oldest lines at its cap. No fire skips the model call and the quorum. A fire still calls the model, only to write the nudge, and the quorum vote is skipped. Applied: `chosen` (fire) or `skipped`; the model's own fire flag is stored as the outcome.
- **Diagnostic phrase (`diagnostic_phrase`, `analysis/phrase_point/`).** `analysis/phrase_worker.rs` listens for `DiagnosticReady`, and for each response with findings asks one yes/no per matched sentence whether the phrase excuses skipped work. Findings answered no are removed from the request's diagnostics and from the session's latest findings, which feed the next reminder. The stored `requests.diagnostics` rows are not changed. Applied: `skipped` or `none`. The question says that quoting the operator's decision or describing the current state is not an excuse, and that blaming a failure on a condition that was there before the change is one.
- **Weasel after the stream (`weasel_after`, `weasel_intercept/after/`).** The stream cut stays the substring match. When a word cuts a stream, a spawned task asks one yes/no on whether the word is used as a weasel word in the text so far, and records the answer as the decision's outcome (`weasel` or `not_weasel`, source `jev_after_stream`, with the word), which is the precision signal for the word list. Applied: `labelled` or `none`.

### Jev decision points: fleet

The fleet points live in `crates/mike-fleet/src/launch/fleet/decisions/`. The fleet definition owns them, not `/settings`: `decisions` {`stop_check`, `wake_check`, `triage`, `commit_message`, `effort`} each take `off`, `shadow` or `on` (default `on`), `workers.<discipline>.decisions` overrides them for one worker, and the global `decisions` toggle still gates all of them. `FleetDecisions` reads the toggle on every call, so flipping it changes the next decision with no restart. A point that is off, or whose call fails, takes today's path for that call.

- **Stop check (`fleet_stop_check`, question set `fleet_stop_check_v1`).** `POST /api/fleets/{fleet}/seats/{session}/stop-facts` is called by the fleet-comms mod's Stop handler. Code reads the seat's uncommitted owned files, the last check against the last change, the open questions and unanswered mail the seat sent to the coordinator or acceptance seat, whether a check is running or queued, the task's last commit, and whether a `fleet_report` for the task is filed and still awaits its verdict (or was refused). A passing check after the last change lets the stop through with no call; uncommitted unchecked changes are pushed back by code, once; a filed report with no verdict lets the stop through with no call; otherwise one call over the head (600 bytes) and tail (900 bytes) of the final message asks whether it claims done, whether the seat waits on something running, a reply to its mail or a verdict on its report, and whether a question is unanswered. While the route answers, the mod does not arm `/goal`; if the route or Jev fails it arms `/goal` as before. Applied values: `pushed_back`, `let_through`, `none`.
- **Wake check (`fleet_wake_check`, `fleet_wake_check_v1`).** Every send in crate `mike` that can reach a fleet seat decides, and a directed send inserts first (see "Message Send Path" in §9): broadcast fanout (`api/handlers/mailbox_fanout_delivery.rs`, which also serves `role:` and `fleet` sends through `mailbox_post_fanout.rs`) and a directed send to one session (`api/handlers/mailbox_post/hold.rs`, called by `threaded_send.rs` and `legacy_send.rs`, so `send_session_message` and `POST /api/sessions/{id}/message` both go through it). The silent-seat wake in `launch/fleet/wake.rs` counts only mail already sent into a request, which a held row never is, so it never wakes a seat for held mail. Mail that mike itself writes with no sender (check receipts, tell mail, gate and start notices) is never held, and launch-layer thread replies (`reply_delivery.rs`) do not call the check. One choice (`wake`, `not_yet`, `unrelated`) against the seat's task, owned files and the message. Held mail is inserted with `mailbox.messages.held_until_turn` and no push is sent; a directed send is inserted held when the check could hold it, and a `wake` answer releases that one message and pushes it. The channel claim skips held rows while the check is on for that seat; the drain delivers them with the seat's next turn; with the toggle or the point off the claim delivers them normally. Never held: mail from the operator or system, replies to the seat's own messages, mail from the coordinator or acceptance seat. Applied values: `held`, `sent`, `none`; `decisions.records` counts them per seat and the run record carries the counts.
- **Check triage (`fleet_triage`, `fleet_triage_v1`).** When a check finishes failed, `check_run.rs` computes one line once: deterministic rules first (a missing module or command, a compile error at a named file, a timeout or kill), then one choice (`retry`, `fix_code`, `fix_env`) over the output tail. The line is stored in `launch.tree_checks.triage` and printed in the receipt. The rules run with the layer off. Applied values: `chosen`, `none`.
- **Commit message against diff (`fleet_commit_message`, `fleet_commit_message_v1`).** After `fleet_commit` lands, two questions over `git diff --numstat` and the diff capped at 8 KB ask whether the message describes the diff and whether the diff holds work the message omits. The answer is added to the report's warnings; it never refuses. Applied values: `warned`, `none`.
- **Effort split (`fleet_effort`, `fleet_effort_v3`).** Each fleet tick records every new seat request with a trigger computed by code (operator, hook, mail, wakeup, tool result, steering) in `launch.request_efforts`; hook and steering turns are machinery by trigger, and a step whose tool calls are all fleet machinery (`mcp__mike__fleet_*`, `AskUserQuestion`, `mcp__mike__send_session_message`) is machinery by tools (`decided_by = tools`) without a Jev call. Jev labels the rest (work, machinery, waiting) in paced batches of eight; a label is kept only at a top probability of 0.6 or above, and a less certain step stays unlabelled; each step's facts carry `started_by` (`mail`, `operator` or `seat`), a mail step's prompt is its body with the `<channel …>` envelope stripped, and a step with no tool calls carries the first 600 characters of its reply. The run record's `effort_split` sums shares by input plus output tokens, and `get_fleet_record` returns the live split while the run is going. Applied values: `labelled`, `none`.

### Jev decision points: launch, mail and tools

These twelve points use the runtime settings `decisions.<point>.mode` on `/settings`, not the fleet definition. Each one asks a narrow question about facts that code collected, then code decides. With the layer off, or when the call fails, the call takes the path that existed before; nothing waits on Jev beyond the decisions timeout. Code that has no application state (the herdr prompt delivery, the change-record watcher, the gate runner, the wright log check) reaches a live decider through `crate::llm::decisions::ambient`, which `serve/workers.rs` installs at start; the CLI installs nothing, so it never asks.

- **Gate blame (`gate_blame`, `gate_blame_v1`).** `launch/fleet/gate_blame_jev.rs` is called from `gate_queue::after_run` when an automatic gate fails. It asks one choice over the newest twelve fleet-seat commits since the gate last passed (seat, changed files, and what the lexical rule found) plus `none`. The picked commit becomes the single suspect, `none` becomes no match, and a failed call leaves the lexical "distinctive words" rule in charge. Applied: `chosen` or `none`.
- **Code finding reasons (`code_finding_keep`, `code_finding_keep_v1`).** `change_record/code_scan/judge.rs` is called by `POST /api/code-findings/{id}/answer` (`mike findings keep`). Two yes/no questions over the rule, the flagged code and the code around it ask whether the reason states a checkable fact that makes the rule wrong there (at least 0.6) and whether it only defers or plays the fix down (at most 0.5). With the layer off, or when the call fails, nothing is accepted: the finding waits for the operator.
- **Change author (`change_author`, `change_author_v4`).** `change_record/watch/author_jev.rs` runs only where the author came out `Unknown` with two or more candidate sessions, and only when a candidate has an edit tool call on the file or a shell command naming the checkout or the file; otherwise no call and no record. It asks one choice over those sessions plus `unknown`, using each session's edit tool calls on the file (whether the text it wrote is in the final file) and its shell commands in the checkout (cut to about 300 characters, keeping the lines that name the changed path). Code works out the time order: each call carries `overlaps_change_window` (yes or no) against the span of the edit window and the shell window, and `ended_seconds_after_change`; no raw timestamps are sent. The same request asks a presence question, whether any candidate's overlapping command or edit writes `changed_file`. A pick is stored as author kind `jev` only when that answer is at least 0.7 and the pick's probability is at least 0.6; otherwise the author stays unknown. Applied: `chosen` or `none`.
- **Blocked dialog (`blocked_dialog`, `blocked_dialog_v1`).** `launch/herdr/prompt/blocked_jev.rs` runs after a prompt stayed blocked for the full poll count. One choice over seven known Claude Code dialogs plus `unknown`, from the last 1,500 characters of the screen. A known dialog replaces the screen-scraping name; `unknown` and failures keep it. A prompt delivered by the `mike spawn open` CLI process, which has no ambient decider, asks serve through `POST /api/decisions/blocked-dialog` (`blocked_remote.rs`, 4 s cap) and falls back to the screen-scraping name on any error or an `off` layer. Applied: `chosen` or `none`.
- **Needs operator (`needs_operator`, `needs_operator_v1`).** `launch/fleet/operator_route.rs` asks one yes/no question for a session note with status `operator` and for a `fleet_decide` escalation: does it need the operator or can the coordinator answer? Below 0.3 the note is tagged `routed-to-coordinator` (or the problem gets a routed escalation event) and the coordinator is mailed; the fleet status and `fleet display` still list it, under "ROUTED TO THE COORDINATOR" instead of "NEEDS YOU". Applied: `sent` (routed), `let_through` (kept for the operator) or `none`.
- **Problem solver (`problem_solver`, `problem_solver_v1`).** `leaves/solver_jev.rs` replaces the model's pick of one of the eleven problem actions with one choice over the dossier. The model is called only on `escalate`, to write the question for the operator; if it cannot, or Jev fails, the model makes the whole decision as before. Applied: `chosen` or `none`.
- **Leaf judge (`leaf_judge`, `leaf_judge_v5`).** `leaves/judge_jev.rs` asks one yes/no question per criterion about the report, the exercised command, the changed tests and the diff, plus per criterion whether the exercised command is the check the criterion names, one yes/no per part of the criterion (`leaves/clauses.rs` splits its part list) on whether a test name, an output line or a diff line shows that part, and, when the report lists unestablished items, whether one of them names something the criterion needs. The report carries `exercised_output` (the end of the newest captured run of the exercised command in this fleet run, `leaves/check_output.rs`) `cited_receipts` (each fleet_check receipt the report names, with its command, exit code and output tail), and `check_tests` (the test case names, read with git at the commit, in the files the command or the changed-tests list name, `leaves/check_tests.rs`). A criterion is shown met at 0.75 or above, at 0.5 or above when the exercised command is its own check, or when every part is shown at 0.7 or above; all shown, with a green exercise and no unestablished item that a criterion needs, passes; any at 0.25 or below fails with a needed line naming the criterion; anything between goes to the model judge as before. The state (`leaf_judge_v3`) never carries Jev's own earlier verdicts, the round number or the floor sha: shown its earlier answers, Jev repeated them and one task looped for ten rounds. Applied: `chosen` or `none`.
- **Mail reply linkage (`mail_reply_link`, `mail_reply_link_v1`).** `POST /api/sessions/{id}/mail/reply-link` (`crates/mike-launch/src/api/mail_reply_link.rs`, exempt from the MCP manifest: "mike-mail mod only") takes the sender, the reply text and up to eight inbox message ids and answers a choice plus `none`. The route answers `decided_by: off` when the layer is off or nothing applies, and a caller falls back to "the newest message from the sender" on that or any failure. The mike-mail mod calls it from its SendMessage hook. The server's own send path (`POST /api/sessions/{id}/message`, `mailbox_post::link_unthreaded_reply`) also asks it, after the message is queued and the sender has its answer (`mailbox_post::spawn_reply_link`), when a send names neither `in_reply_to` nor `thread_id` and the recipient mailed the sender in the last 24 hours; a chosen message attaches the send to its parent's thread as its reply. A pick below probability 0.5 (`MIN_LINK`) links nothing and is recorded as `none`. Applied: `chosen` or `none`.
- **Project merge suggestion (`project_merge`, `project_merge_v1`).** `GET /api/projects/merge-suggestions` pairs projects by shared git remote, same name, same last folder name or nested path and asks one yes/no question per pair (at most twelve new questions per read, answers remembered for an hour). Pairs at 0.7 or above are returned with the older project as source; nothing is merged. The projects page lists them as "Possible duplicates" (`ProjectMergeSuggestions.svelte`), and each row's Merge opens the project settings dialog with the target chosen, so the operator still confirms. Applied: `suggested` or `none`.
- **Thread status (`thread_status`, `thread_status_v1`).** After a work-thread checkpoint, `work_threads/status_suggest.rs` asks whether the latest state shows the thread finished or parked. At 0.8 or above, and only while the status is `active`, `implementing` or `review`, it adds a `finding` entry to the thread; the status is never changed, and one entry is written per state. The facts carry `hours_since_last_checkpoint`. No `done` or `parked` suggestion is written when the checkpoint is under 48 hours old and its `next_up` or newest non-finding entry names a wait (waiting, awaiting, pending, blocked, requested, until) on a deploy, review, merge, check, CI or PR. Applied: `suggested` or `none`.
- **Docs agent (`docs_agent`).** `scripts/docs-agent/steps/analyze.py` asks one yes/no question per doc category (architecture, schema, guides, UI help) through `POST /api/decisions/ask` (`crates/mike-features/src/api/decisions_ask.rs`), so each call is a `decisions.records` row like every other point. The route accepts only the points listed in `EXTERNAL_POINTS` with their question set (`docs_agent`, `docs_agent_v1`) and answers `decided_by: jev` with the answers, or `off` when the layer or point is off, in shadow, or the call failed. On `off`, or when mike is not reachable, the script uses its chat-completions classifier. Applied: `chosen` or `none`.
- **Log grouping (`log_group`, `log_group_v2`).** `wright/watch/logs_jev.rs` runs inside the wright log check after the digit-collapse grouping. Groups of one component whose wording shares at least half its words, where one group is under the repeat threshold, are asked as pairs (at most twenty per check, stopping at the first failure); pairs at 0.8 or above are merged under the larger group's wording, pairs below 0.3 are recorded as kept apart (`skipped`), and pairs between leave the groups as they were. The question is "Do `line_a.message` and `line_b.message` report the same problem?", with "same statement or error; only names, numbers or identifiers differ" against "different SQL statements, tables or error kinds". Before the word-overlap test and before asking, the text both wordings share up to its last `:` (and always the sqlx slow-statement prefix) is dropped, so only the distinct text is compared and shown; without it sqlx slow-statement pairs were 2,867 of 3,041 calls and scores sat at 0.53-0.82 around the merge line. A verdict is remembered per (target, wording, wording) in a process map and read back from `decisions.records` (`reuse::recent_answers`, seven days, same state), so a pair is asked once, not once per check. Applied: `chosen` or `none`.

### Jev decision points: where each outcome comes from

The loop scores a point only from labels in `decisions.outcomes`, and a label is `right` or `wrong`. `decisions_loop` runs the set-based syncs in `crates/mike-base/src/llm/decisions/outcome_sync.rs` (SQL in `llm/decisions/sql/outcomes/`) once per pass over the last 30 days. Each sync writes at most one label per record and source, and a second pass adds nothing. Where a point has no source below, no later event in the database says whether its answer was right.

The operator-turn reaction is used only for the two note points below (`next_turn_reaction_after_note`). It counts only turns the operator labelled (`memory.operator_turns.outcome_source = 'operator'`), never a turn closed by the judge, because the judge's outcome comes from Jev's own `turn_judge`: accepted or shipped is `right`, corrected is `wrong`, anything else gets no label, and a decision that applied nothing (`none`) is not labelled. The plain `next_turn_reaction` source is no longer synced for any point: it scored a record right exactly when the operator did not correct the turn, whatever Jev answered.

Retired sources stay in `decisions.outcomes` as history, but the loop ignores them: `decisions.loop_store` (`labelled.sql`, `point_counts.sql`) leaves out every (point, source) pair in `RETIRED_LABEL_SOURCES` (`llm/decisions/retired.rs`). The pairs are `next_turn_reaction` for `diagnostic_phrase`, `text_origin`, `directive`, `step_class`, `ended_on`, `prod_detect` and `steerer_checklist`; `steerer_llm_verdict` for `steerer_checklist`; `turn_guard_label` for `verifier_precheck` and `turn_guard_precheck`; `operator_label` for `turn_judge`; and `next_turn_reaction_after_note` for `commit_message` and `rule_check`. The sources that replace them follow.

- **Session judge (`session_judge`).** `operator_turn_mix`: the session's operator-labelled turns. A `success` is right when more turns were accepted than corrected, a `failure` when more were corrected, a `partial` when both happened; sessions with fewer than two operator-labelled turns and unknown answers get no label. The record keeps the bundle model's own outcome and quality beside Jev's. `session_shipped` covers `success` and `failure` once the session has had no request for two hours (`sessions.sessions.last_seen`): a `success` is right when the session pushed (`workspace.change_events`, kind `push`, not attributed by Jev) and was not closed in frustration (`memory.operator_turns.outcome_source = 'frustration_close'`), wrong when it was closed in frustration; a `failure` is right when closed in frustration, wrong when the session pushed and was not. `partial` and `unknown` get no label. Evidence names the push event and the frustration turn.
- **Lesson supply (`lesson_supply`).** `sent_lesson_verdict`: `memory.supplied_item_verdicts` for the lessons the call kept, in the same request (a `used` lesson makes it right, hand verdicts win). `held_lesson_verdict`: a lesson the call held, supplied later in the same session; if it proved `used` the hold was wrong. The record's `request_id` is the pipeline's in-process counter, not a `requests.requests` id, so the match is by session: the record's `session_id` with the lesson id, a proxy-route item supplied within two minutes after a `sent` record, or any time after a `held` one. Session and agent lessons are labelled because their ids reach `memory.supplied_items`; lessons the recall injector keeps are not recorded there, so those records have no label yet.
- **Search grade (`search_grade`).** Two sources. At call time `search_used_reference` labels each graded result the session cited (relevant is right, irrelevant is wrong). `search_result_used` runs from SQL: the record keeps its `memory.search_events` id (`composed.verdict.search_event_id`; older records match by the query text in the 7 days before) and, once the event's `used_final_at` is set, a graded-relevant result that was cited makes it right, a cited result graded irrelevant with no relevant one cited makes it wrong, and a record whose results were all graded irrelevant and none cited is right. A record whose relevant results went uncited gets no label.
- **Label pre-label (`label_prelabel`).** `operator_gold_label`: the call-time write comes from an in-process map that a restart empties, so `operator_eval_label` compares each turn's pre-label in `composed.answers` with the newest operator label (`eval.labels`, source `spa`, axis `reaction`) for the same turn: equal is right, different is wrong. Both write the same source, once per record and label.
- **Proposal order (`proposal_order`).** `operator_proposal_decision`: the call-time write has the same restart problem, so `placement_decision` reads each `proposal_<lesson id>` answer's accept probability and `memory.lesson_placement_reviews` after the record: right when the probability is at least 0.5 and the operator accepted, or below 0.5 and declined; wrong otherwise. Directive and skill-draft proposals keep only the call-time write.
- **Mail reply link (`mail_reply_link`).** `asker_followed_up`: the composed verdict carries `linked_message`, the uuid of the message the reply was linked to. The reply is the message that answers it from the replier within five minutes of the record. Right when the original sender writes next in that thread (a reply to it, or the same thread) within 24 hours; wrong when that sender mails the replier again with no reply link within an hour (a re-ask); right wins when both are present. A reply that draws neither gets no label. Records written before `linked_message` existed have no label.
- **Commit message (`commit_message`) and rule check (`rule_check`).** `operator_reaction_after_note`, only for a warning that was delivered and only from operator-labelled turns. A correction after the warning means the warning was right; an accepted turn means it was not. The notes have no evaluation rows, so the intervention sync does not cover them. The three rows written earlier as `next_turn_reaction_after_note` came from judge-closed turns and are retired. Labels from the commit that landed and the session's next diff are #307.
- **Thread pick (`thread_pick`).** `supplied_card_verdict`: the verdict on the card that `memory.keeper_supplies` recorded for the decision (`signals[].decision_record_id`), found in `memory.supplied_items`.
- **Recall topic (`recall_topic`).** `recalled_lesson_verdict`: the record keeps the request, the project and the mapped topics; the lessons of those topics that `memory.supplied_items` shows were supplied in that request are labelled by `supplied_item_verdicts` the way lesson supply is (a `used` lesson makes it right). A record with no request (the tether route's background call) is matched on its session instead: the lessons of those topics supplied to that session within 30 minutes after the record, once that window has closed.
- **Semantic tag (`semantic_tag`), topic merge (`topic_merge`), repeats grouping (`repeats_group`) and log grouping (`log_group`).** No source. The answer changes what is shown or grouped, and no table records whether an operator or a later step agreed with it.
- **Lesson shape (`lesson_shape`) and topic assign (`topic_assign`).** `lesson_operator_verdict`: the lesson ids are kept in the record's `composed.verdict.lesson_ids`. A lesson the operator archived (reasons `operator`, `rejected_by_operator`, `not_a_lesson`) makes the decision wrong at once; a lesson still standing seven days later makes it right.
- **Lesson relate and placement (`lesson_relate`).** `placement_review`: `memory.lesson_placement_reviews` for the placed lesson (accepted is right, declined is wrong). Relation answers for a rule that is not a lesson yet carry no lesson id and get no label.
- **Supply verdict (`supply_verdict`).** `hand_verdict`: the operator's own check on the same item (`supplied_item_verdicts.hand_verdict`) against the verdict Jev gave; the item id is in `composed.verdict.item_id`.
- **Skill trigger (`skill_trigger`).** `expected_trigger`, written when the eval compares Jev's picks with each test message's `should_trigger`: right when at least three quarters of the batch matched.
- **Text origin (`text_origin`), directive (`directive`), step class (`step_class`), ended on (`ended_on`) and diagnostic phrase (`diagnostic_phrase`).** No outcome source until a gold set exists. The old `next_turn_reaction` label said only whether the operator corrected the turn, which does not show whether Jev's answer was right.
- **Prod detection (`prod_detect`).** `message_anchor`, from the message text in the record's state, and only where the text settles the answer: a message that is exactly a nudge (`continue`, `go on`, `go ahead`, `carry on`, `proceed`, `keep going`, `?`, `status`, `any update`, `ping`, `still there`, with trailing punctuation, any case) is a nudge, and a message of 60 characters or more is not. Jev's `only_nudge` answer at 0.5 or above says nudge; it is right when it matches. Messages in between get no label. Shadow and `on` records count.
- **Steerer checklist (`steerer_checklist`).** `steerer_nudge_reply`: the live evaluation of the same operator turn and trigger request (`steering.evaluations`, `mode = 'live'`, a delivered nudge, `label_source = 'session_reply'`, outcome `right` or `wrong`, `verdict_json.fires` true) says whether the nudge sent was right. The record is right when Jev's `fires` equals that (fired and the nudge was right, or held and the nudge was wrong). Shadow records count.
- **Verifier pre-check (`verifier_precheck`) and turn guard pre-check (`turn_guard_precheck`).** `precheck_decision`: the fire's reply label (`steering.evaluations.outcome_label`, `right` or `wrong`) against the verdict's `send`. Right when it sent a nudge that was right or held one that was wrong; wrong otherwise. The old `turn_guard_label` copied the fire's label as if it were the pre-check's, which scored a hold as right when the nudge was right.
- **Turn judge (`turn_judge`).** `operator_gold_axes`: the operator's own labels (`eval.labels`, tier `gold`, source `spa`, newest per axis) for the turn's reaction and delivery against Jev's composed reaction and delivery. Right only when every gold axis present matches, wrong when any differs. A delivery label of `not_applicable` is not scored because Jev cannot answer it, a record without composed axes is skipped, and a turn with no gold axis gets no label. `memory.turn_outcomes` is no longer used because its value could come from the judge. The replay (`decisions_replay`) uses the same rule and only turns with a gold axis.
- **Probe session (`probe_session`).** `later_operator_turns`: the composed verdict lists each session and its answer. A "probe" answer is wrong if that session later has operator-opened turns (`memory.operator_turns.opened_by`) and right if it has none after 24 hours; a "real session" answer is right when such turns exist and gets no label otherwise. A call is wrong if any of its sessions was wrong.
- **Criteria contract (`criteria_contract`).** No source. A criteria answer covers one authored list, and no table records an operator verdict on a criterion.
- **Fleet triage (`fleet_triage`).** `next_check_same_tree`, for `retry` answers only: the next check of the same command on an unchanged tree (`launch.tree_checks.state`) passing is right, failing again is wrong. `fix_code` and `fix_env` get no label because no later event separates them.
- **Fleet wake check (`fleet_wake_check`).** `woken_seat_acted`, for woken messages only (`sent`): the record carries the message uuid. Right when the seat consumed the message within 10 minutes and either replied or a request carried it, wrong when it did not. Held messages get no label.
- **Fleet stop check (`fleet_stop_check`).** `next_stop_facts`, for `pushed_back` answers: written at the seat's next stop check, labelled from the facts gathered then. Right when the seat worked after the push (a tree change to its files, a commit, a filed report, or a check finished after the push time kept in `PUSHED`), wrong when none of them happened. `let_through` answers carry `task`, `seat` and `decision` in the composed verdict; their label `next_task_state` comes from `stop_let_through.sql` over `launch.fleet_events` for that fleet's run and task, within 30 days: wrong when a `floor_failed` or a `verdict_recorded` with `passed = false` follows the let-through, right when a passing `verdict_recorded` follows or the fleet is `done` with neither, no label otherwise.
- **Gate blame (`gate_blame`).** `next_gate_pass`: the composed verdict names the picked seat. Right when that seat's commit landed (`launch.fleet_events`, `commit_landed`) between the failed gate and the next passing gate of the same run (both in `workspace.change_events`, label `gate`), wrong when the gate passed without one. A "nobody" pick gets no label.
- **Problem solver (`problem_solver`).** `problem_after_24h`: the composed verdict carries the problem id and the decision. Wrong when `launch.fleet_events` shows the same problem opened again, or escalated after a decision other than `escalate`, within 24 hours; right otherwise once 24 hours have passed.
- **Leaf judge (`leaf_judge`).** `acceptance_verdict`: the record carries the report's note uuid and Jev's verdict. Right when the acceptance seat's verdicts on that note (`verdict_recorded` events with a session) agree (a pass against all criteria passed, a fail against any failed). Every live `verdict_recorded` event is the leaf judge's own (no session), so that source rarely fires; `task_after_pass` reads the task after the verdict instead. The report's `report_filed` event gives the run and task. A `pass` is wrong when a `commit_landed` event follows on the same run and task, and right once the run's fleet is `done` or `failed` with no such commit. A `fail` is right when a commit lands on the task and a passing verdict (every criterion of one report passed) follows. A later pass with no commit between gets no label: new evidence on the same code is what a fail asks for, and the report event does not carry the commit, so the sync cannot tell it was the same evidence. A `fail` with no later pass gets no label. The later verdicts come from the same judge, so this is weaker evidence than an acceptance seat's verdict.
- **Change author (`change_author`).** `next_commit_author`: the first `commit` row in `workspace.change_events` within six hours after the record, by one of the candidate sessions, whose paths contain the changed file (or whose checkout is the changed path, for a shell change). Right when the committing session is the pick, wrong when it is another candidate, including after an `unknown` pick. The hourly sync reads only unlabelled records from the last day, since a record past its six-hour window can no longer gain a label. A commit row's session comes from the fleet seat trailer or from the shell commands that ran in the checkout, never from this point's answer, and rows Jev attributed (`detail.author = 'jev'`) are skipped.
- **Fleet effort (`fleet_effort`), needs operator (`needs_operator`) and blocked dialog (`blocked_dialog`).** No source. `workspace.questions` records only which session settled a question and whether it was escalated after a timeout, so it cannot tell an operator answer from a coordinator answer for `needs_operator`; the other two have no later event that confirms or contradicts the answer.
- **Project merge (`project_merge`).** `operator_merge`: the source and target ids are in the record's composed verdict. Right when `projects.projects.merged_into_id` shows the merge after the suggestion; wrong when the pair is still unmerged 14 days later.
- **Thread status (`thread_status`).** `operator_status_change`: right when the thread is `done` or `parked` and was updated after the suggestion; wrong when the thread is still open 14 days later. `thread_kept_moving` is the earlier wrong: a `checkpoint` entry in `work.thread_log` within 24 hours after the suggestion (for a `parked` or a `done` suggestion alike), while the thread is not `done` or `parked`.

## 18c. Session state

Every part of mike that needs to know what a session is, whether it is still running, why it ended, or whether a lesson has already been given in its current context reads one set of facts kept on the session row and two tables beside it (temet-ai/mike#626). A reader no longer works these out for itself from the cwd, the registration row or a class guess. The rules and their Rust mirrors are in `crates/mike-base/src/session_state/`; the writers are in `crates/mike-base/src/store/persistence/session_state/`. Columns, functions and tables: [`SCHEMA.md`](SCHEMA.md#sessionssessions).

### The facts on the session row

Migration `20261213100001_sessions_state_columns.sql` adds these nullable columns to `sessions.sessions`. `first_seen` stays the start and `last_seen` the time of the latest request.

| Column | What it holds | Written by |
|---|---|---|
| `kind`, `kind_rule` | What the session is, and the evidence that decided it (below) | first sight, the dossier, the hourly sweep |
| `launcher`, `launcher_rule`, `launched_for` | Who started the session, the evidence that decided it, and what for (below) | first sight, the hourly sweep |
| `seat_role` | `plain`, `template` or `fork` for a launched session | first sight, the hourly sweep |
| `client`, `client_version` | The client and its version, such as `claude_code` and `2.1.337` | first sight, then the session's main-lane requests |
| `model` | The model of the session's latest main-lane request | the session's main-lane requests |
| `request_facts_at` | Capture time of the request the three facts above came from | the session's main-lane requests |
| `permission_mode` | The permission mode the session was started with | first sight |
| `context_window` | The context window a client reported | Codex observations only; NULL for Claude Code sessions, whose requests do not show it |
| `parent_session_id` | The session this one continues | first sight |
| `last_heartbeat_at` | The latest heartbeat or lease renewal | registration, lease renewal, Remote Control heartbeats |
| `ended_at`, `ended_reason` | When and why the session ended | the end writers (below) |

First sight runs inside `session_tree::admit::admit`, in the transaction that creates or finds the row: `admit` calls `first_sight::apply` (`store/persistence/session_state/first_sight.rs`) in both cases. For a new session it reads the session's newest `launch.launches` row and whether a `wright.investigations` row names it, classifies, and writes kind, rule, seat role, client and version, permission mode and parent in one UPDATE that also inserts the session's `first` context row (`began_at = first_seen`, `reported_by = 'first_sight'`). Both commit or roll back with the session row. For a session that already exists it fills only facts that are still NULL and writes the kind only when the new evidence supersedes the stored rule; a sighting that adds nothing writes nothing. The client and version come from the `user-agent` header, else from the `cc_version=` and `cc_entrypoint=` text in the body (`extract::request::entrypoint::client_facts`). The permission mode comes from the sighting, else from `--permission-mode` in the launch's `claude_args`, else `dontAsk` for a Wright investigation (`identity::WRIGHT_PERMISSION_MODE`). The parent comes from the sighting's hint, else, when a launch row was read, from the scratchpad path (`session_parent::scratchpad_parent_session`).

Client, version and model then follow the session's own main lane. Capture's existing `last_seen` update (`request_write_orchestrator.rs`, `write_request_initial`) sets them in the same statement when the request is main-lane (turn origin `primary` or `primary_first` and no agent id, `session_state::request_facts::is_main_lane`) and its `created_at` is later than `request_facts_at`. An older request never overwrites a newer one whatever order the transactions commit in, a missing value keeps the stored one, and subagent requests write none of them.

Codex sessions get the same facts from their observations. `observation_write::apply` calls `PersistHandle::copy_runtime_session_facts` (`store/persistence/session_state/client_facts.rs`) in the observation's own transaction, right after `runtime.session_facts` is updated: client (`runtime`), version, model and context window, each through `coalesce(new, stored)`, so a NULL in an observation never clears a value the row holds, and an observation that changes nothing writes no row version. The same transaction records kind `codex` and calls `follow_runtime_lifecycle`, which ends the session with `runtime_ended` when the observed lifecycle is `ended` or `failed`, and clears a `runtime_ended` end when a later observation reports the session running again. Migration `20261213100011_sessions_codex_facts_backfill.sql` made the same copy for the Codex sessions recorded before the change. Remote Control's channel touch (`channel_touch.rs`) calls `fill_client_version`, which writes `client_version` only where it is NULL. The session list and head SQL (`rehydrate/session_listing_tail.sql`, `session_head.sql` and the others) return `kind`, `lifecycle`, `ended_at` and `ended_reason` from the view, beside `last_status`.

### What kind of session it is

`kind` is one of `interactive`, `stage`, `print`, `ask_kit`, `fleet_seat`, `template`, `workflow`, `subagent`, `wright_engineer`, `codex`, `agy` and `unknown`. `session_state::kind::classify` takes the evidence a writer has and returns the kind with the rule that decided it. The rules, highest rank first, with the rank `sessions.kind_rule_rank` gives them (migrations `20261213100003_sessions_state_functions.sql` and `20261230100001_sessions_kind_stage_functions.sql`):

| Rule | Rank | Evidence | Kind |
|---|---|---|---|
| `launch_seat` | 13 | a launch whose seat starts with `template-`, or that has a non-empty `run_id` and a seat that does not start with `coordinator` | `template` or `fleet_seat` |
| `wright` | 12 | a `wright.investigations` row for the session | `wright_engineer` |
| `codex` | 11 | sighted through the runtime (`SightedVia::Runtime`) or a Codex observation | `codex` |
| `ask_kit_cwd` | 10 | the cwd contains `/.local/state/ask-kit/` or `/warm/cwd` | `ask_kit` |
| `stage_cwd` | 10 | the cwd is a TemeT or temet-work stage folder (`session_state::kind::is_stage_cwd`): under `/.temet/worktrees/`, a `temet-work*/state/worktrees/` or `temet-work*/state/readers/` folder, or a project's `.claude/worktrees/readers` or `.claude/worktrees/issue-<number>` folder. The two cwd rules never match the same folder | `stage` |
| `entrypoint_sdk` | 9 | a `cc_entrypoint=` value starting with `sdk` | `print` |
| `path` | 8 | a cwd under `/tmp/` or containing `/scratchpad` | `print` |
| `probe` | 7 | the dossier's probe regex matched the first prompt and no Jev verdict exists yet | `print` |
| `jev_probe` | 7 | the regex did not match and the Jev verdict is yes | `print` |
| `probe_rejected` | 7 | the regex matched and the Jev verdict is no | what the rules below the probe give |
| `lane` | 6 | the dossier's lane counts | `workflow` or `subagent` |
| `legacy_class` | 5 | no writer since #626's second change; rows the first change's hourly sweep filled from the old `memory.turn_facts.session_class`, which migration `20261224100000` dropped, keep it | `operator` gave `interactive`, `synthetic` gave `print`, the other four themselves |
| `launch_plain` | 4 | a launch that is not a seat | `interactive` |
| `entrypoint_cli` | 3 | any other `cc_entrypoint=` value | `interactive` |
| `flow` | 2 | flow admission | `interactive` |
| `none` | 1 | nothing | `unknown` |

A stored kind changes only when `sessions.kind_rule_supersedes(new, old)` is true: there is no stored rule, the new rule ranks higher, or a `probe` is replaced by `probe_rejected` at the same rank. `KindRule::rank` and `KindRule::supersedes` mirror the SQL. So lower evidence never overwrites higher, and a provisional probe can be withdrawn. `agy` has no writer yet.

The writers are first sight; the dossier, which records lane and probe evidence through `PersistHandle::record_kinds` (`dossier/build/mod.rs`) before it upserts `memory.turn_facts`; a Codex observation (`record_kind` with rule `codex`); and the hourly sweep (below). The class that judges, steerers and the semantic worker read is `sessions.session_class_of(kind)` (`interactive`, `stage` and `unknown` map to `operator`; `print`, `ask_kit`, `wright_engineer`, `codex` and `agy` to `synthetic`; the rest to themselves). Its readers (turn-judge eligibility, the turn projection, eval rejudge and `eval.turn_population_v`, steering promotion counts, steering facts, the dossier view, seat memory, the semantic SQL in mike-knowledge and others) read only the kind; a session with no kind yet is not judged and gives no semantic items until the sweep fills it. `memory.turn_facts` holds no class. The semantic worker is woken by a genuine turn in a session of an operator kind, and by a session with genuine turn facts whose kind becomes one (`trg_sessions_semantic_turn_sources_kind`). `roster_candidates.sql` picks roster side calls with `kind = 'interactive'`.

A `stage` session is one a TemeT or temet-work daemon started in a stage folder and runs unattended: nobody types into it, and its prompt is written from an issue (#604). Every actor that acts on `interactive` sessions acts on `stage` ones too: `actors::policy` puts `Stage` in `PEOPLE`, `PEOPLE_AND_SEATS` and `PEOPLE_SEATS_AND_CODEX`, and the turn-judge SQL lists it beside `interactive`. Only lesson delivery tells them apart, through `OPERATORS` (`interactive` and `unknown`): see the lesson audience under §18 (Lesson supply). Migration `20261230100003_reclassify_stage_sessions.sql` moved the stage-folder sessions seen in the 7 days before it to `stage`.

### Who started it, and what for

`kind` says what a session is; `launcher` and `launched_for` say who started it and what for (#695, migrations `20261231211300` and `20261231211301`). They stand beside the kind and never change it, and every actor policy still decides on the kind. `launcher` is one of `person`, `mike_spawn`, `mike_fleet`, `temet_herdr`, `temet_work`, `ask_kit`, `mike_job` and `other_program`. `launched_for` is a JSON object with whichever of these keys are known: `issue` (`owner/repo#number`), `step`, `stage`, `role`, `purpose`, `run_id`, `seat`, `launch_id`, `asker` (the session that asked), `kit`, `ask`, `job` and `program`. It is NULL when nothing is known.

A program that starts a session says so in the request header `x-session-origin`; [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md#what-a-launcher-says-about-a-session) holds the contract. `session_state::origin::classify` takes the first rule of this table that has evidence, and `sessions.launcher_rule_rank` gives each its rank:

| Rule | Rank | Evidence | Launcher and what for |
|---|---|---|---|
| `header` | 9 | an `x-session-origin` header whose `session=` is the request's own `x-claude-code-session-id`, or that names `ask_kit` and carries no `session=` | what the header says; a launcher name mike does not know becomes `other_program` with the name in `program`, and `person` becomes `other_program` when the entrypoint is an `sdk` one |
| `launch` | 8 | a `launch.launches` row for the session | with a `run_id`, `mike_fleet` with `run_id` and `seat`; without, `mike_spawn` with `launch_id` |
| `wright` | 7 | a `wright.investigations` row for the session | `mike_job` with `job` `wright_<mode>` and `run_id` |
| `ask_kit_cwd` | 6 | the folders that give the kind `ask_kit` | `ask_kit` |
| `temet_cwd` | 5 | a folder with `/.temet/` in it; one with `/.local/state/temet-work/` in it, or another stage folder `is_stage_cwd` knows | `temet_herdr`; `temet_work` |
| `prompt` | 4 | the first prompt starts with `Label a new issue of a software project` or `Summarize the work done so far on issue #` | `temet_herdr` with `purpose` `label` or `summary` |
| `entrypoint_sdk` | 3 | a `cc_entrypoint=` value starting with `sdk`: the session was started with `claude -p` or the SDK, so never by a person at a prompt | `other_program` |
| `entrypoint_cli` | 2 | any other entrypoint | `person` |
| `none` | 1 | reserved; no writer | |

A header with a different `session=`, or without one from any other launcher than `ask_kit`, is ignored and the rules below it decide. A program's child process inherits its environment, so without this check a `claude` started inside a launched session would be recorded as launched for the same work.

First sight writes the three columns in the same UPDATE as the kind. A later sighting replaces them only when its rule ranks higher (`sessions.launcher_rule_supersedes`), so a header that arrives after a fallback wins and a fallback never replaces a header. The folder the rules read is the one the session started in, not the one of the later sighting. The hourly sweep fills sessions that have no launcher from their launch row, Wright row, first folder and kind rule, newest first (`launcher_sweep.rs`, partial index `sessions_launcher_pending_idx`).

mike keeps the header in `requests.requests.request_headers` and never sends it upstream: `extract::headers::filter_request_headers` drops it. The `proxy-forward` sidecar passes it to mike on the routed leg and drops it from everything it sends straight to Anthropic, the failover leg and upgrade handshakes both (`route/legs.rs`, `route/upgrade.rs`).

These read it: `GET /api/sessions` (fields, and the filters `launcher=`, repeatable or comma-separated, and `issue=`), `GET /api/sessions/{id}/state` and `/head`, the MCP `list_sessions` and `get_workspace_roster`, the workspace briefing ("started by temet_work for mike#629 review (reviewer)"), the who-wrote-this check's client fact (`llm/text_origin`), the session page's header and the sessions list (both say nothing when a person started the session), and the session judge. The judge's rule `program-v1` (`judge_worker/session_end/defaults.rs`) gives a session a program started the end label `program_run`, or `fleet_seat` when its kind is a fleet seat or template, in place of the model's end label. It fires for every launcher but `person`, and for `mike_spawn` only when nobody typed anything but the launch brief. It applies whether or not the live bundle's `default_rules` list it.

### Whether a session is running, and how it ends

`sessions.lifecycle(last_seen, last_heartbeat_at, ended_at, lease_renewed_at, released_at)` gives one of four answers, and `session_state::lifecycle::Lifecycle::of` mirrors it:

- `ended` when the later of `ended_at` and `released_at` is at or after the latest of the three activity times, or when there is an end and no activity at all;
- `active` when `last_seen` is within 15 minutes (`ACTIVE_WINDOW_MINUTES`);
- `open` when a heartbeat or lease renewal is within 15 minutes but no request is;
- `idle` otherwise.

Any request, heartbeat, registration or lease renewal after an end reopens the session with no write. A captured Codex exchange counts from when it began: Codex exits as soon as its last response ends, so that exchange is often recorded after the reaper has ended the session, and recording it moves `last_seen` no further than the end (`advance_activity`, `runtime/capture/exchanges.rs`). `sessions.effective_end` returns the end that holds, or NULL.

Every reader of liveness or of an end reads the view `sessions.session_lifecycle` (`session_id`, `lifecycle`, `ended_at`, `ended_reason`, `last_active_at`; migration `20261213100004_session_lifecycle_view.sql`). It joins `workspace.session_registrations`, because a binary from before this change writes only the registration: its SessionEnd sets `released_at`, which reads as ended, and its re-registration or lease renewal moves `registered_at` or `lease_expires_at`, which reads as activity (`lease_renewed_at` is the later of `registered_at` and `lease_expires_at` minus 15 minutes). When the session's own `ended_at` is at or after its last activity, the view shows that end and its reason, so a release written later (the reaper releasing a registration the lapse sweep already ended) does not replace it. Otherwise the end is a release a binary from before this change wrote, and the reason reads `released` with no `ended_reason` stored.

The readers are the roster's `fetch_session_liveness` (which keeps its `uncaptured` grace and maps `active` and `open` to live, `idle` to stale), mail recipients (`mailbox/resolve_recipients.sql`), condition presence (`conditions/sql/presence.sql`), the fleet correlation nodes, the gone-launch closure, and the Wright `stale_launches` check, whose stored query migration `20261213100010` rewrote off the old `runtime.session_activity(bigint)` function, which migration `20261224100001` dropped.

Every writer that ends a session writes `ended_at = greatest(now(), last_active_at)` and its reason only where the view does not already read the session as ended, so within one end the first reason is kept, and the new end is never earlier than the activity it closes. `PersistHandle::end_session`, `end_sessions` and `end_session_by_uuid` (`store/persistence/session_state/record.rs`) lock the session rows first and then run that UPDATE; the reaper (`workspace/reap_end.sql`) and the launch closures (`record_launch_closed.sql`, `record_fleet_launch_closure.sql`) carry the same guarded UPDATE in a data-modifying CTE of their own statement. A writer that also releases the registration ends the session before or in the same statement as the release, so the session reads its own reason and not `released`. Which writer sets which reason is listed in [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md#how-a-session-ends).

The hourly sweep, `session_state::sweep::spawn_session_lifecycle_sweep` (worker `session_lifecycle_sweep`, role `session_lifecycle` with no needs, one machine at a time through `worker_role_admission`), runs one pass at boot and then every hour (`PASS_EVERY`). Each pass first ends with reason `lapsed` every session the view reads as not ended whose `last_seen` and `last_active_at` are both more than 24 hours old (`LAPSED_AFTER_HOURS`); a live lease counts as activity through `lease_renewed_at`, so a leased session is never a candidate. It then gives a kind to every session that has none (`kind_candidates.sql`), from its launch, Wright row and cwd, or `unknown` with rule `none` when none of these applies, and then a launcher to every session that has none and has evidence for one (`launcher_candidates.sql`). Each step takes 500 sessions a statement (`SWEEP_BATCH`) and stops after a short statement or 20 statements (`SWEEP_STATEMENTS`). The partial index `sessions_kind_pending_idx` keeps the kind candidates cheap to find once most sessions have one.

### How the parts that act on a session decide (#634)

Every part of mike that acts on one session (the judges, lesson supply, the who-wrote-this check, the correction classifier, the probe, prod detect, the steerers and turn guard, weasel_after, the roster side call, memory keeper cards, seat memory, mail wakes, Remote Control inject and the fleet stop and wake decisions) decides from one view of the session before it acts. `session_state::actors::SessionView` holds the session's kind and kind rule, its lifecycle and last activity from `sessions.session_lifecycle`, and the model calls made for it in the last 24 hours (`llm.calls`, refusals left out). `PersistHandle::actor_views` loads views for a batch of sessions in one query (`store/persistence/session_state/actor_views.sql`); `actors::calls` keeps them in an in-process cache for 60 seconds, and the LLM usage sink adds each recorded call to the cached count, so the count between loads includes this machine's own calls.

Each actor declares its own `Policy` beside its code: the kinds it acts on (`PEOPLE` is interactive and unknown; `PEOPLE_AND_SEATS` adds fleet seats and templates; `SEATS`; `PEOPLE_SEATS_AND_CODEX`), an optional window counted from the session's last activity (24 hours for the judges, supply verdict, lesson-supply callers and the side call), whether it leaves ended sessions alone, and whether its calls count against the cap. `actors::decide` checks, in order: the feature is on, this machine can run the call, the kind, ended, past the window, and the cap; the first that fails is the skip reason. Workers screen their whole candidate batch (`actors::screen`); proxy-path actors read the cache only (`decide_cached`) and act as before on a miss while the view loads off the request path. A Decider built `with_policy` returns `Asked::skipped` without a call. Rejudge and eval runs judge history on purpose, so they read the kind only and do not count.

What each actor did stays in its own history (verdicts, `decisions.records`, interventions, goals). Every model call made for a session carries the session and the actor on `llm.calls.actor`: a Decider puts its subject's session, turn and point on the call, and other callers set `LlmCallContext::for_session` on the client or `SideCallChain::with_call_context`. The total all actors put on a session is limited by `session_actors.daily_call_cap` (default 500 a day): each counting actor checks it, and as a backstop the LLM client refuses a counting actor's call for a session whose cached count is at the cap, recording `refused_session_cap`. A lesson decided for a session is kept as a `lesson_decided` memo per context, and the roster side call's backoff as a `side_call_backoff` memo, so neither is asked again after a restart. The turn judge judges a turn once: after the operator's reaction exists, or once its session has ended or been quiet 20 hours, and never again for a bundle that has a live verdict with a reaction (`operator_turns/eligibility.rs`). `state.session_actor_figures(from, to)` reads the effect for any period (see [`SCHEMA.md`](SCHEMA.md)).

### Contexts: what a compaction starts

A session's context is the stretch of conversation the model holds; a compaction or a clear starts a new one, and a whole re-send or a recreate (a `thread` create with no summary) does not. A context starts at only three events: first sight (the `first` row above), a compaction the proxy sees, and a compaction or clear a client reports. Each is a row of `state.session_contexts`; a client report is first stored once in `state.session_context_reports`, keyed by the client's own event id, so a resent report is a no-op.

The proxy sees a compaction in the held stage. `held_blocks::scan` hashes the compaction summary a request opens with (`Scanned::summary`, carried on `held_blocks::Observation`). When `pipeline::held::Pending::bind` runs after the capture id is minted, it compares that hash with the cached current context (`session_state::current::summary_is_new`); only a new hash starts a context. It caches a temporary context row that begins when the held stage first saw the request (before any stage placed anything, so a lesson placed on that request stays held), and spawns `PersistHandle::record_proxy_compaction`, whose returned row replaces the cached one. A re-send that opens with the same summary does nothing. `bind` returns `BindOutcome { starts_context, continues }` to the supply writer (below).

A client reports through `PersistHandle::record_context_start(session, ClientCause, Reporter, ClientEvent { event_id, at })`, where `ClientCause` is `Compacted` or `Cleared` and `Reporter` is `Tether`; a client cannot report a first context. tether calls it through `POST /api/sessions/{id}/client-report` (`record_client_context`, temet-ai/mike#631). The mike mod's `refresh` flag on the for-prompt route carries no event id and starts no context.

Both writers take `pg_advisory_xact_lock(hashtextextended('state.session_contexts', session_id))`, so two mikes writing one session take turns, and then reconcile. A proxy sighting's interval runs from the completion of the session's last main-lane request before the summary's request (`proxy_began_at`, else `first_seen`) to the time the held stage saw it (`sighted_at`). `session_state::contexts::assign` matches each `compacted` report to the sighting whose interval contains its time, else to one within 1 second of it (`REPORT_SLACK_MILLIS`), nearest first, lower row id on a tie; each sighting takes the earliest report, and `cleared` reports never match. The result depends only on the evidence, not on the order it arrived in. A matched row begins at the earlier of the report's time and `sighted_at`; an unmatched sighting begins at `proxy_began_at`; an unmatched report gets a row of its own that begins at its time. One compaction is one row whichever side reported first. Reconcile reads the last 30 days of one session's rows and reports. The 1-second slack is enough because the client and the capturing mike read one host clock through the machine's sidecar.

The current context is `state.current_context(session_id)`: the row that began last, the higher id on a tie, so an older clear that arrives late does not become current. A session seen before this change has no row and reads as one context. The proxy keeps the current row per session in `session_state::current` (capped at 4,096 sessions), loaded on a miss by `pipeline::held::load` within its 300 ms budget beside the held blocks. The for-prompt route (`api/lesson_delivery.rs`) reads `current_context_of` on every call within `REQUEST_PRIME_BUDGET`, because another mike may have written the newest row, and keeps the cached answer when the read fails.

### Lessons and topics held per context

A held lesson records when it was placed (`held_at` on `lesson_cache::holdings::Held`, restored from `memory.lesson_holdings.held_at`). `SessionHoldings::holds` counts it as held only while the current context began at or before `held_at` (`holdings::in_current_context`), so a compaction makes the session's lessons offerable again with no forget step, and whole re-sends never do. When the current context is unknown, lessons stay held. `record_lesson_holdings` refreshes a row's `held_at` when it is older than the current context's start.

On the client route, a lesson the for-prompt answer offered becomes held only once a later call lists it in `held_versions` (`track_client_holdings`), when the client sends `held_versions` (tether does). A client that sends none is held on the offer as before (`record_given`). The mod's `refresh` flag no longer forgets anything.

Recall topics are held the same way. `SessionHoldings::holds_topic` is true when a topic was recorded since the current context began; the for-prompt catalog (`lesson_delivery::catalog_for_prompt`) and the proxy's memory note (`reminders/session_lessons.rs`, `catalog_topics`) leave held topics out. Topic holdings are restored at boot from `memory.supplied_items` with the lessons.

What a request carried is recorded in `memory.supplied_items` by `lesson_delivery/supplied.rs`. Topics are rows with `item_kind = 'topic'`: proxy topics from the stage's injected list (route `proxy`), and client topics read from the body by `recall_injector::client_topics::topics_of`, which takes a plural "Project memory topics relevant here:" line inside a `proxy-memory-note` block as the mod's (route `mod`), a singular or plural line outside such a block as tether's (route `tether`), ignores a singular line inside the block (the proxy's own form), and matches names only against the project's known topics. Client rows are now once per context instead of once per session: a row is skipped only when the same session, route and item already has one since the current context began, and a request that starts a context or continues a thread (`BindOutcome`) records every client item it carries. Every write skips a row its own request already wrote. Proxy rows stay one per request. The supply-verdict queue (`pending_verdicts.sql`) and its coverage check (`wiring_checks.rs`, `supply_verdict_coverage`) skip topic rows, and `OUTCOME_COUNTS` still counts one per session and lesson. Standing lessons (those `mike learning promote` writes into `.claude/rules/mike-lessons.md`) reach a session through Claude Code's rules loading, not through a stage, so the same capture task reads the rules file's block from the request body (`lesson_delivery/standing_file.rs`: the `… — lessons mike learned for this project` heading line, then its consecutive `[lesson:N rev:M]` lines; a tag in a tool result or a tether line does not count) and keeps the union of those ids per session in `memory.standing_lessons_seen`. Under thread continuation only a context's first request carries the block, so the table is written at a session's start, after a compaction and at a subagent's start. The supply-verdict pass's `record_standing.sql` then adds a `standing` row only for a lesson in the turn's session's row there, near the turn's prompt or ending, whatever project the session is bound to (#576).

### Scoped work and continuing actor assessments

The ownership and extension contract is in [Scoped work](SCOPED_WORK.md). Roster now consumes
`state.session_work` claims instead of selecting one installation-wide batch. Accepted turn changes
persist pending generations transactionally; bounded executors claim due sessions fairly, retain
independent retries and fence completion. Each result is consumed through the existing session
goal and peer briefing reads. Other actor/scope migrations remain tracked in milestone 15.

The verifier continues an assessment it saved for the session, in `state.actor_checkpoints`
(`steerer/fleet/assessment/`, `scoped_work/checkpoints.rs`). The assessment is accepted in the transaction
that stores the verdict, the note and the completed input. Tool calls are read once, in portions that are
saved on the way (`steerer_eval/portions.rs`). A written verdict forks from the Claude conversation of the
last accepted version (`llm/claude/thread.rs`, `llm/openrouter/thread_call.rs`), or is built from the saved
assessment when that conversation cannot go on.

An input that a limit makes wait keeps its accepted model answers in `state.session_inputs`
(`scoped_work/answers.rs`), so its next attempt on any machine asks only the refused question. The
lesson proposer takes its daily call in the transaction that claims a correction
(`store/persistence/proposal_claim.rs`), so one claim finds a used-up allowance for all sessions and
`state.allowance_claims` records when. The crate with the proposer's settings supplies the limit
through `LessonHooks::proposal_allowance`. A correction of a session on the `(no project)` sentinel is
left out, and the trigger `corrections_placed` on `sessions.sessions` queues it again when the session
gets a project (mike#570). Steering steps without an operator turn end after five
minutes by a sweep (`end_turnless_steps.sql`). Work of the two judges that their claim leaves out is
settled every ten minutes (`session_jobs/left_out.rs`, `settle_left_out.sql`), also while a judge is
switched off, so open rows are work that can still be done.

Actor cache misses decline optional calls until facts are available. Background text-origin and
main-steerer paths recheck current session state. Shared call admission records a consumed attempt
before dispatch, with durable rolling session/provider windows and atomic receipt association.
Historical supply work has its own attribution and does not consume the live session allowance.
Proxy lesson-floor and recall-topic model evaluations run in bounded background work; later matching
requests consume their assessments. Direct API evaluation may await the same model paths.

`state.worker_roles` distinguishes expired ownership, quota waits and other admission refusals from
a running role. The worker page, health notices and Wright read that classification. A disabled
role remains intentionally off. LLM role admission returns its actual refusal and hands back an
owned lease during a local quota hold.

### Reading the states (#633)

Dawid, a session or Wright asking what mike knows about a session, project or machine now gets the answer the parts act on, from one route per state. Each route reads the loader its state's parts read, so it cannot disagree with them. All are `GET`, `Exempt` from the MCP bridge (`crates/mike/src/api/manifest/state.rs`, handlers in `crates/mike/src/api/state_routes/`); the ask-kit mike kit's `state.mjs`, `measures.mjs` and `session-actors.mjs` read them.

| Route | Answers | Read from |
|---|---|---|
| `/api/sessions/{id}/state` (a number or a session uuid; 404 when unknown) | facts, place, lifecycle, the current context and all contexts, what the context holds (blocks of the latest root, held lessons, lessons decided in the context, client stages, memo kinds), calls in 24 h by actor beside `daily_call_cap`, steers, last judged turn per judge | lifecycle and 24 h calls from the `SessionView` loader (`PersistHandle::actor_views`, #634); the context from `state.current_context`; the rest from `session_rows.rs` |
| `/api/projects/{selector}/state` | the project through `select_project`, each location with machine, default branch, instruction files and check commands (#645), sessions per location over the last `SESSION_WINDOW_DAYS` days, and the placement breakdown per machine | `select_project`, `projects.unresolved_breakdown` |
| `/api/machines`, `/api/machines/{name}` (name or uuid) | every machine's `state.machine_now` row: build, heartbeat, up basis, roles, capabilities, sidecar | `machines_now()` and `machine_by_name_or_uuid`, the read behind `mike machine list` and the role gate |
| `/api/mike/state` | `status`, `alerts`, `notices`, each machine's `state.mike_now` row, the worker roles (`roles`, null with `roles_known` false when the last read is over two minutes old), each actor's work (`work`, `work_known`, `work_read_at`) and the `state` section of `/api/health` | the same `gather` as `/api/health` (`mike_state::alerts::evaluate`), so its status equals `/api/health`'s |
| `/api/state/measures?from=&to=` or `?deploy=` | the milestone's measures for a period, or for the 7 days before and the 7 days after a deploy time; `actors`, what each actor did in that period; and `work`, where each stands now, when the period ends now | `state.milestone_measures(from, to)`, `state.actor_progress(from, to)`, `state.actor_work` |

**The state each decision read.** Before the stages run, `mutation_stages.rs` stamps the request's transformation manifest (`schema_version` 2) through `state_stamp::current` (`crates/mike-features/src/proxy/engine/state_stamp.rs`). The `state` object holds `settings_version`, `boot_generation` (the `state.boots` id), `session_kind` and `kind_rule` (from the actor `SessionView` cache) and `context_id`; each is null when unknown. A request that skips mutation (an exempt one) carries no `state`, and a version 1 manifest reads without it. Every `llm.calls` row carries `boot_id` and `settings_version`, which `PersistHandle::insert_llm_call` takes from the current boot and the in-force settings attached to the handle, so a call and a request trace back to the settings and process that made them.

**Measures.** `state.milestone_measures(p_from, p_to)` returns one row per measure (`measure`, `value`, `detail`) and has no stored baseline: the weeks before and after a deploy are two calls of one function. The measures are `repeated_blocks` and `repeated_block_sessions` (`requests.injected_blocks` rows with `repeat_of_request_id`), `calls_on_unattended_kinds`, `calls_after_quiet_day`, `turns_judged_twice`, `lesson_questions_repeated_in_context`, `session_calls_without_session` and `max_calls_one_session_24h` (passed through from `state.session_actor_figures`), `unresolved_sessions` (detail: reason to sessions) and `misplaced_sessions` (both from `projects.unresolved_breakdown`), and the repeats in the 30 minutes after a `state.boots` start against other times: `steerer_repeats_after_restart`, `steerer_repeats_other_times`, `turn_judge_repeats_per_hour_after_restart`, `turn_judge_repeats_per_hour_other_times` (detail per machine). `projects.unresolved_breakdown(machine, since, until)` replaced `project_state/unresolved_breakdown.sql`; `mike project show --unresolved`, `scripts/project-breakdown`, the project state route and the measures all call it.

**Wright checks over the states** (migration `20261217100003_wright_state_checks.sql`, each a bounded `sql` read through `bounded::findings`):

| Check | Reports |
|---|---|
| `lease_without_live_holder` | a worker role whose `state.worker_roles` status is `holder_down`, `stopped`, `held_by_nobody`, `lease_expired` or `not_admitted` |
| `setting_machine_cannot_run` | a setting in force that an up machine holding a role that needs it cannot run, from the `setting:<key>` rows of `state.machine_now.capabilities` |
| `setting_no_machine_can_run` (migration `20261231211000`) | a setting in force that no up machine can run, from the same rows |
| `judged_after_end` | judge calls (`session_judge`, `turn_judge`, `session_end_judge`, `supply_verdict`) made more than an hour after the session's `ended_at`; param `window_hours` (24) |
| `calls_without_session` | `llm.calls` rows with no session whose actor is in `params.actors` (the `SESSION_ACTORS` list; a test keeps the two equal); param `window_hours` (24) |

What wakes a check and what it can be narrowed to (#781):

| Check | Woken by | Narrowed to |
|---|---|---|
| `lease_without_live_holder` | role, machine | the role that changed, or the roles a changed machine held before or after |
| `setting_machine_cannot_run` | role, link, machine, settings | the machine; a settings change runs it whole |
| `setting_no_machine_can_run` | role, link, machine, settings | nothing: it asks about every machine |
| `llm_role_errors` | link, dependency | nothing: its failure share is taken over every machine's calls |
| `request_failures` | request error | nothing: it counts over every machine |

`scoped_work_stuck` (migration `20261231210504`) reports each actor whose `problems` in `state.actor_work` is not empty.

**The work of each actor.** Every open piece of session work has one standing in `state.session_work_standing`: `ready` (the claim takes it now), `running`, `refused` (a limit, a pause, or no machine that can serve it), `waiting` (an earlier step, or asked again later), `scheduled` (due later on purpose), `left_out` (the claim never takes it), `off` (switched off, or its only machine is down) or `failed`. The view repeats the rules of the two claims, and the tests `ready_is_what_the_claim_takes` and `roster_ready_is_what_the_claim_takes` compare them. Each session loop writes its own record, `session_job:<actor>`, so a switched-off actor can be told from a running one; a delivery is judged by the record of its session's machine alone. `state.actor_work` counts the standings per actor beside the last 24 hours of `state.actor_progress` and names the problems: `ready_not_taken` (over 30 minutes), `held_too_long` (refused or waiting over 6 hours), `keeps_failing` (8 attempts), `repeats_calls` (at least 20 and 10% of a day's calls) and `stores_nothing` (a pass with a fault, and nothing stored for 6 hours). Those limits are written only there. `/api/mike/state`, `/api/state/measures`, the Settings row "Work per session" and `scoped_work_stuck` all read that view.

A block sent twice stays with `injection_repeats` (§4.9). The machine probe (`crates/mike-features/src/machine_probe/`) writes a `setting:<key>` capability row for each checked model setting in force (`setting_rows`, run by `record_settings` in `refresh.rs`): `ok` says whether this machine can run what the setting names, and `detail` ends with ` | roles: <roles that need it>`.

**Liveness readers.** The session-embedding graph and nearest-session reads (`crates/mike-knowledge/src/store/persistence/session_embeddings/`: `project_graph_nodes.sql`, `project_graph_edges.sql`, `nearest_sessions.sql`, `nearest_sessions_same_project.sql`) show and order by `sessions.session_lifecycle.last_active_at`, not `last_seen`.

**SPA.** The session page has a state panel before the delivery panel, the nav has a `/machines` page, the home `CapabilityBanner` reads the alerts of `/api/mike/state`, and the project page has a locations panel.

## 19. Judgement-Driven Improvement

Full reference: [`IMPROVEMENT_LOOP.md`](IMPROVEMENT_LOOP.md). This section is the domain-layout summary; that doc is the plain-words explanation for a future session or the operator.

The turn judge already labels every turn's `reaction` (`memory.turn_verdicts`). Before 2026-09-29 a `corrected` verdict was display-only. The **lesson proposer** (`crates/mike-lessons/src/lesson_proposer/`) closes that loop: run from the quiescence worker's tick, it selects resolved `corrected` verdicts above a confidence floor it hasn't examined yet (`crates/mike-lessons/src/store/persistence/lessons/proposals.rs`, anti-joined against `memory.lesson_proposal_evidence`; a session on the `(no project)` sentinel waits until it has a project), asks a model whether the correction generalises into a rule, compares it with the project's nearest active lessons by embedding distance and lets one model call decide store, skip, update, merge or contradicts for each (recorded as a `write_time` `memory.lesson_relations` row and applied by nightly consolidation; see `docs/IMPROVEMENT_LOOP.md`), and writes a `raw`-stage `memory.lessons` row plus an evidence row. The lesson goes to the project the session is in when it is written, not the one it was in when the correction was picked; a session that has no project then gets no lesson and no evidence, and its saved proposal keeps waiting (`placed_project` in `proposals.rs`). A candidate promotes itself to stage `daily` once enough corrections back it (`judge_lessons.auto_promote_min_evidence`, `crates/mike-base/src/settings/meta_improvement.rs`); otherwise it waits on the operator's approve/reject (`crates/mike/src/api/improvement/lessons.rs`). Feature-gated by `judge_lessons` (default off, `crates/mike-base/src/feature_toggles/mod.rs` — the default-off-mutation-and-egress rule applies, since the proposer sends turn text to a model).

**Supplied memory and its review.** Every lesson and work-thread card put into a request is recorded in `memory.supplied_items`. The **supply-verdict pass** (`crates/mike-lessons/src/judge_worker/supply_verdict/`, lease role `supply_verdict`, gated by `judge_lessons`) labels each settled item `used`, `came_back`, `corrected_anyway`, `ignored` or `not_applicable` in `memory.supplied_item_verdicts`, 25 items per pass, then judges again up to 50 Jev verdicts written under an older question set (`rejudged` in the pass counts). An item is judged on its span: the turn that carried it and the machine-opened turns after it up to the operator's next genuine message (`memory.turn_facts.reply_window_segment_ids`). `pending_verdicts.sql` waits for the supplied turn's facts row and for every span turn to close; `span_turns.sql` and `span_tool_calls.sql` load each span turn's opening, files and final reply, and one line per tool call (the call's main argument from `tools.uses.input`: Bash command, file path, pattern and so on, never a whole Write or Edit input), each line at most 200 bytes. The model judge's message shows the supplied turn's tool calls (3 KB a turn), files and reply, then each machine turn as `<<<machine turn k of n: …>>>` blocks (at most 20: the first 19 and the last), and names the reply the operator's next message follows. It stops a pass at the first call the shared limiter refuses (`rate_limited: true`); the rest stay pending for the next pass. It runs on every 10-minute tick of the lease holder at any hour and whatever the traffic, since its calls are OpenRouter side calls on the steerer key and do not compete with the operator's sessions, and at once from `POST /api/supplied-items/verdict-pass`, which skips the lease. Its instructions are the `supply_verdict.system_prompt` setting. The overnight search grading (`rerank_nightly`) also catches up outside its window: a tick that finds no finished pass in the last 24 hours runs when the machine is idle. Each keeps its last run in its worker record (`state.workers`, [Mike state](#decision-mike-state-records-what-each-running-mike-has-loaded-runs-and-depends-on)), seeded on the first boot that keeps records from the newest row it wrote (the newest verdict, the newest pass trace), and logs every tick: at info when it ran, at debug with the reason when it skipped. The lesson proposer (quiescence worker) records its passes in its own record and runs at once from `POST /api/lessons/proposer-pass` (409 when `judge_lessons` is off). `GET /api/learning-loop` (`crates/mike/src/api/learning_loop.rs`) lists the loop's twelve stages in order (`capture`, `turn_judge`, `session_judge`, `lesson_proposer`, `lesson_relations`, `consolidation`, `learning_promote`, `lessons_commit`, `supply`, `supply_verdict`, `search`, `memory_review`), each with its switch, last run, `running_since`, last outcome or skip reason, the rows it wrote in the last 24 hours (one index-bounded query), its run-now route, `healthy` (false when it is on and wrote nothing while the stage feeding it did, or its job is failing) and the loop's `broken_at`. Every model prompt of these workers is a `Text` setting read at the start of each pass, blank falling back to the built-in text (`crates/mike-base/src/settings/memory_prompts.rs`): `rerank_nightly.grading_prompt`, `lesson_proposer.{proposer,relate,placement,shape,topic,skill_author,skill_review,skill_trigger}_prompt` and `lesson_relations.{proposer,adjudicator}_prompt`. The **daily memory review** scheduled job (`memory_review`, `scripts/memory-review`, `memory_review.enabled`, run now through `POST /api/scheduled-jobs/memory_review/run`) starts `claude -p` with file edits refused. It reads what memory returned (`memory.search_events`, supplied items and their verdicts) beside what each session did next, checks every link of this chain produced output, and records the patterns as findings on the memory-keeper work thread and as GitHub issues. Its instructions are the `memory_review.brief` setting. After the brief the script adds every project lesson review accepted since the last daily review (`GET /api/state/project-reviews`, read page by page): the window ends at the `until` the first page gives, the session records it as `project_reviews_until` in the data of its note, and the next window starts there. When a page cannot be read the run goes on without the reviews and asks for no value, so the next run is given them. The **project lesson review** (`crates/mike-lessons/src/project_review/`, worker `project_review`, gated by `judge_lessons`, no lease role of its own) works on one project's lessons and continues from its last version in `state.actor_checkpoints`; see [`SCOPED_WORK.md`](SCOPED_WORK.md#project-lesson-review) (mike#800).

**Where scheduled jobs find their scripts.** `crates/mike/src/scheduled_jobs/root.rs` resolves each job's root: a source checkout holding `scripts/<job script>` (the working directory or the executable's ancestors) wins; otherwise a shipped job runs from the release install's `share/mike`, whose `scripts/` the archive carries (`scripts/release/script_assets.py` is the list). Jobs marked `checkout_only` (`lessons_commit`, `memory_review`, `kit_reviews`, `usage_audit`, `six_hourly_fixture`) are never taken from the package; without a checkout they report `needs_checkout` and are not scheduled. Jobs get the proxy's database URL as `MIKE_DATABASE_URL` when the service environment does not set it. A job that is a mike subcommand (`Job::mike_command`: learning promotion, the learning audit, lesson relations, the decisions loop) runs its script when one is found, and otherwise the running service's own binary with that subcommand, so it runs on a machine with neither a checkout nor `share/mike/scripts`. No scheduled job runs Python: `learning_promote` and `learning_audit` run `sh` wrappers (`scripts/learning-promote`, `scripts/learning-audit`) that `exec` `mike learning promote` (`mike-lessons` `lesson_promotion/`) and `mike learning-audit` (`learning_audit/`); `scripts/learning_audit/` no longer exists and the archive does not ship it. `mike learning promote` routes each accepted lesson (`memory.lesson_routes`: `standing`, `injection` or `covered`; a lesson whose audience is `operator` is never `standing`, because the rules file loads in every session of the checkout, stage sessions included), writes the standing set to `<checkout>/.claude/rules/mike-lessons.md` with every lesson tagged `[lesson:<id> rev:<n>]`, writes the same bytes into every live linked worktree of that checkout (`lesson_promotion/worktrees.rs` reads `<common git dir>/worktrees/*/gitdir`; the exclude line goes once into the shared `info/exclude`), and removes a left-over `artifacts/learning-memory` folder (migration `20261115140200_remove_learning_memory_copy` deleted the `accepted-learning-memory` sources and the locations earlier versions registered); `learning-audit --sync` registers no folder. `mike doctor` reports runnable jobs, a provider for the background workers, Codex hooks and the prompt assistant.

**Daily kit reviews.** The scheduled job `kit_reviews` (`scripts/kit-reviews`, `kit_reviews.enabled`, off by default; checkout-only, not leased: a machine whose ask-kit config names no `machines` stands aside, nice 19, timeout 2 hours, daily once between 02:15 and 04:59 UTC) keeps the ask-kit kits current and reviewed. In order: it finds ask-kit (`ASK_KIT_BIN`, else PATH, else `~/.local/bin/ask-kit`; the version in its `package.json` must be 0.8.0 or newer); runs `ask-kit kit update --machines --json`; runs `ask-kit improve --label --max 400`; reads `ask-kit improve --json --offline` and starts one `claude -p` session (model `KIT_REVIEWS_MODEL`, default opus, at effort `KIT_REVIEWS_EFFORT`, default medium, through `localhost:9988`, `--permission-mode bypassPermissions`, 35 minutes each) for each of up to three kits: first those with a `review-*` branch that still holds unmerged commits, then the one with the most signals, then those whose last review is longest ago, never reviewed first. The session starts in the kit's source folder, follows the ask-kit-improve skill and works in a new git worktree of the kit's repository on `review-<date>`; it runs the repository's tests once, merges its fix to the default branch (through a pull request and its checks in the ask-kit repository, by a push elsewhere) and deletes the branch. It tags nothing and publishes nothing to npm. A kit whose source is an installed copy (the Claude plugin cache or `node_modules`, as for the `code` and `sessions` domains) is reviewed from `KIT_REVIEWS_ASK_KIT/domains/<kit>` and skipped, with a logged line and without using one of the three places, when that is unset. Every review is recorded (`changed` with the merged commit, `no-change`, or `blocked`) and summed up in a session note of kind `report` titled "Kit review: <kit>". After the sessions the script runs `ask-kit kit update --machines` again, and when ask-kit's own main has a newer version than the installed one it installs that main on this machine and the others (npm's global folder and the Claude Code plugin), so what was merged runs everywhere the same morning. A failing step does not stop the next one; the script exits 1 at the end if a kit or machine could not be updated (error, diverged, has changes, updated but packages not installed, not fetched), labelling failed, a review session failed, timed out or left a fix unmerged, or a machine did not get ask-kit's new version, and its last stderr lines carry one summary per step, which is what the job history shows. Logs are under `~/.local/state/mike-kit-reviews/<date>/`. `scripts/test-kit-reviews` covers it with stub `ask-kit` and `claude` binaries.

**Liveness report.** The `wiring_liveness` worker (`steerer/structural/wiring_worker.rs`, started in `serve/workers.rs`, first pass five minutes after start, then every six hours, no toggle) runs the checks of `wiring_checks.rs` and writes each unhealthy result to `steering.wiring_findings`, keyed by check kind and subject: a stage applied on under 0.1% of the last 2,000 manifests, a fleet event kind with a writer and no row in seven days (`never_fired.rs`), a toggle off for over 14 days, a shadow question or steerer never promoted, a dormant steerer, a scheduled job without a success in 36 hours (192 for the weekly jobs), closed fleets without a `rule-audit` run, supply-verdict and search-grade coverage under 80% of items 24 to 72 hours old, and lessons never retired. A finding stays open, its figure refreshed, until a pass finds the subject healthy; one statement per pass writes the findings and resolves the rest. `GET /api/liveness` returns the findings and `get_stats` carries them as `liveness`.

An approved **directive proposal** (`memory.directive_proposals`, a repeated instruction or a confirmed handback — unrelated to the judge) reaches a lesson the same way, one per target project, linked back via `memory.directive_lessons`.

The turn guard's evidence gained three pieces without changing when a question fires: an outcome label on ordinary live-pass rows, not just holdback rows (`steerer.turn_guard.label_live_passes`, `crates/mike-features/src/store/persistence/steering/guard/labels.rs`); relapse-question evaluations carrying up to three similar earlier corrections as recorded evidence (`crates/mike-features/src/steerer/guard/semantic_evidence.rs`, `record` mode only); and an operator "was this right?" label on any delivered wake (`PATCH /api/steering/evaluations/{id}/label`).

Every lesson, directive and guard question gets an `eval.rates` `action_effect` row (family added by migration `20260929000001_improvement_schema.sql`): a before/after corrected-share comparison for a lesson or directive, or the question's own holdback-vs-treated arm comparison for a guard question — never a number borrowed from the other action kind's convention. Below its read point the actions feed reports `not_enough_data` with the sample size, never a bare percentage.

Surfaced under Sessions › **What the judge did** (`/sessions/improvement`, `/sessions/improvement/guard`, `/sessions/improvement/lessons/[id]`) in the SPA; Sessions › Judge (`/sessions/labelling`, unchanged) keeps the judge's own accuracy and cost, with a banner pointing at the new area. "Review labels" is removed from the navigation; label review now happens only where a label decides an action.
