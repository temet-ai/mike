---
title: Codex Responses capture
status: active
created: 2026-11-11
updated: 2026-12-26
summary: Complete Codex proxy capture, shared body references, and the authentication and transport boundary.
session_id:
  - 83f69e4d-2806-46e6-8748-85f6ad4cbb16
---

# Codex Responses capture

Verified against **codex-cli 0.167.1** (`codex --version`, 2026-11-11). Re-verify on every Codex
upgrade: the facts below are observed behaviour, not documented contract.

Managed app-server client development is covered in
[Developing the Codex client](CODEX_DEVELOPMENT.md). Its crate boundary is separate
from this wire-capture path.

## How to start a captured Codex session

Start Codex as usual: `codex`, `codex exec` in a script or service, the desktop app, or a tool
that opens Codex. One top-level setting in `~/.codex/config.toml` sends every session of that
Codex home through mike:

```toml
openai_base_url = "http://127.0.0.1:9987/codex"
```

`:9987` is mike's sidecar (`crates/proxy-forward`). A deploy writes the setting when
`~/.codex/config.toml` exists. To write or remove it by hand:

```bash
scripts/codex-hooks/install --codex-home ~/.codex --proxy-only --route
scripts/codex-hooks/install --codex-home ~/.codex --unroute
```

`--route` writes the setting only when the sidecar answers `GET /codex/route-health`. It keeps an
address that isn't mike's, and leaves the rest of the file as it is. Codex reads the setting when
it starts, so a session or a Codex background server that is already running keeps its old address
until it is restarted. `mike doctor` warns when Codex is installed and the setting is missing.

`--unroute` also leaves the empty file `mike/route-off` in the Codex home. Deploys and the shell
shortcuts below pass `--unless-off`, so they leave such a home alone. `--route` without that flag
removes the file and routes Codex again.

A failed step never fails a deploy. It prints `WARNING: Codex sessions on this machine may not reach
mike`, and the installer's own line above it gives the reason.

`scripts/shell/cdx.zsh` has two shortcuts for Zsh: `cdx` is plain `codex`, and `cx` is `codex`
without approvals or sandbox. When the setting is missing they run the installer, and if it is
still missing they print `UNCAPTURED` and start Codex anyway. The shell function `cx` is unrelated
to the Cargo wrapper at `scripts/cx`.

`mike spawn open <folder> --runtime codex` gives its session an address of its own on `:9988`,
which wins over the setting; see the [Codex setup guide](user-guide/codex.md#connect-codex).

A successful reply is not a capture receipt: [verify the prompt and reply in
Sessions](user-guide/codex.md#check-capture).

### What the sidecar does

The sidecar reads the first line of each connection. A plain HTTP request for `/codex` or
`/codex/…` takes the Codex route (`src/codex/`, `src/route/codex/`):

| Request | Answer |
|---|---|
| `GET /codex/route-health` | From the sidecar: `{"lane":"codex","mike":"up"}`, or `down` or `unknown` |
| WebSocket upgrade | From the sidecar: `426 Upgrade Required`, so Codex uses HTTP |
| Anything else while mike is up | Sent to mike at the same path, with the client's pid added |
| Anything else while mike is down | Sent to OpenAI, **not captured** |

Down is decided as for Claude Code: a request that arrives in the first 15 seconds of an outage
waits for mike, and after that requests go to OpenAI at once. A request also goes to OpenAI when
mike could not be reached, or answered 503 with `x-mike-capture-unavailable: 1`, which means it
sent nothing on. A request that fails after mike took it is answered 502 and is not sent again.

On the way to OpenAI the sidecar picks the upstream as mike does (below), removes `/codex` and a
`/pid/…` or `/launch/…` segment from the path, and drops `x-session-origin` and every `x-mike-*`
header. Each such request is logged at `warn` as `request sent past mike, NOT captured`.

## What mike does with it

The proxy bind (`:9988`) serves `/codex/{*rest}` (`crates/mike-features/src/proxy/responses_capture/`):

1. The request body is streamed without an unbounded whole-body buffer. The upstream is chosen from the credentials: a
   `chatgpt-account-id` header means a ChatGPT login and goes to
   `https://chatgpt.com/backend-api/codex`; any other request goes to `https://api.openai.com/v1`.
   Override with `MIKE_RESPONSES_CHATGPT_UPSTREAM` / `MIKE_RESPONSES_OPENAI_UPSTREAM`.
2. Eligible model turns can receive pending Mike mail and reminders. The provider crate
   appends one user input message containing explicitly external context while preserving
   existing JSON bytes and unknown fields. Unchanged requests retain their wire encoding;
   changed requests are forwarded as identity JSON with stale encoding, length and digest
   headers removed. Headers otherwise use the shared request filter.
3. The response streams to the client unchanged. `mike-codex` incrementally extracts response
   identity, observed model, status and nullable usage into common operational facts. A terminal
   SSE event is recognized before transport EOF: a client closing after that event is not an
   aborted response. A fully relayed Content-Length body is also complete without another poll.
   Per-frame parsing is bounded at 1 MiB; oversized or invalid frames are reported as observation
   gaps. Complete capture and forwarded bytes are unaffected.
4. A WebSocket upgrade on `/codex/responses` that reaches mike itself is answered `426 Upgrade
   Required` and recorded as `transport = websocket_refused`; one that reaches the sidecar is
   refused there and not recorded. Codex 0.167.1 then falls back to HTTP POST with SSE for the
   rest of the session (observed on both auth routes).
5. Spawned sessions use `/codex/launch/<Mike-session-UUID>` as their provider base URL.
   The proxy validates that open Codex launch, binds the native thread to its reserved
   identity, and keeps child threads distinct. Ordinary `/codex` traffic can register
   its native thread directly. The sidecar uses `/codex/pid/<pid>`: every session resolved
   from that traffic, child threads included, is registered with that pid. Both segments are
   removed from the upstream URL, and a path that carries both is refused. Hooks are not
   required for capture or identity.

### How a session ends

Codex sends no message when it exits, and Mike's hooks stay off, so the pid is what ends the
session. The sidecar looks up the process at the other end of a connection once, when the first
request on it goes to mike (`crates/proxy-forward/src/codex/client_pid/`), and gives up after
500 ms:

- **macOS**: `lsof` names the process.
- **Linux**: `/proc/net/tcp` gives the socket and `/proc/<pid>/fd` the process that holds it. Codex
  hides its open files, seen in 0.179.0, so it doesn't show up there. The sidecar then takes the only
  `codex` process of the same user. When several run, it takes the one that started at most 10
  seconds before the session did, which the `session-id` header tells (a version 7 UUID holds its
  time). When none or more than one fits, for example for a resumed session, the pid is left out.

Mike registers the session with that pid and the machine's boot id. The workspace reaper checks
the process every 120 seconds; once it is gone, the registration is released and the session ends
with `ended_reason` `reaped_dead_pid`. A session run by Codex's background server has the server's
pid.

A request registers its session before it is forwarded. Recording the exchange afterwards only
renews the lease of a registration that is still held, and stamps the call with the time the
response ended, so a record written after Codex exits does not reopen the session.

A session without a pid stays on the roster until its lease has lapsed for 24 hours. That is also
the case for Codex sessions from `mike spawn open … --runtime codex`.

## Capture and storage

Every exchange retains its complete request and response content, including unknown
fields and events. Parsing supplies model, usage and status projections; a parser gap
cannot remove bytes from capture. Interrupted streams retain the bytes received and
are marked incomplete. Original and forwarded request documents share a reference
while forwarding is unchanged. Injection records a separate sent document with unchanged
chunks referenced from the original. A request that carries mail has both complete documents persisted
before forwarding; any other injected request has them persisted when the exchange ends.
An accepted request gets a durable mailbox delivery link before response relay; explicit
acknowledgement alone marks mail read. Failed receipt writes retain staging for recovery.

`mike-codex::capture` divides bodies into chunks and compares them with chunks from a
known predecessor. The generic store carries matching chunk IDs forward and inserts
new bytes using returned IDs. Each document has its own ordered references, so
identical requests remain separate occurrences and reconstruction needs no recursive
chain. No global hash lookup or content-hash index is involved.

The stream uses file staging instead of an unbounded memory buffer. Chunk boundaries
bound working memory; they do not truncate payloads. Failed commits retain staging
for recovery. The existing session view lists exchanges and reads a body only when
opened, without adding another persistent browser copy.

This capture path introduces no automatic content expiry, per-body limit or storage
quota. Sessions with captures are excluded from automatic session expiry. Retention
and deletion policy are separate operator decisions. Existing bounded metadata
projections and legacy diagnostic retention do not govern these documents.

Full proxy capture needs no switch. The old diagnostic record remains a metadata projection; it does not add a second copy of these bodies.
Missing usage stays unknown, and a completed response is separate from mail receipt
or fleet acceptance.

### Correlation, with its evidence

`correlation` (JSONB) says where each id came from or that it is unknown. Sources, in order: the
`session-id` and `thread-id` headers, then the `x-codex-turn-metadata` header (`session_id`,
`thread_id`, `turn_id`, `request_kind`, `workspaces`), then `<cwd>` in the body's
`<environment_context>` in retained diagnostic evidence. Routine streamed requests use
headers for correlation. A prewarm request has an empty `turn_id`, recorded as unknown.
A provider UUID alone does not prove Mike session identity. Nothing is read from
`experimentalRawEvents`.

## From exchange to turn

When a Codex exchange ends, `responses_capture/turns.rs` also writes it as a row of
`requests.requests`, through `record_request`, the write a Claude Code request goes through. The
prompt then opens an operator turn, and the jobs that read turns, tool calls and answers read
Codex's too: the turn judge, the correction classifier, the steerers and the session jobs. They ask
the shared `Decider`, so mike's own decision model (`local_answers.model`) answers.

| In the row | Where it comes from |
|---|---|
| Prompt | the user messages after the model's last output that belong to the running turn (`mike_codex::exchange`), without the context Codex writes itself (`AGENTS.md`, `<environment_context>`, a skill, an aborted turn) |
| Tool results | the call outputs after the model's last output |
| Answer and tool calls | the `response.output_item.done` events, stored as stream blocks and `tools.uses` |
| Path | `/codex/responses`, whatever launcher segments the wire path had |
| Request headers | as captured, so the row holds Codex's turn id and user agent |

The row holds what the exchange added; the complete bodies stay in the capture documents. It has no
token usage, which is in `runtime.model_calls`.

The threads Codex opens for itself (a title, a memory pass) are not listed on the workspace roster.

What opens no turn:

- a subagent's thread, a thread title, a compaction or a memory pass (`thread_source` other than
  `user`, or `request_kind` other than `turn`). They stay captured, without a row;
- a prompt sent again after its answer broke off: the row joins the turn it already opened;
- a thread another Codex thread started with `create_thread`, until somebody types in it.

Who wrote a prompt is decided as for Claude Code. A user agent of `codex-tui`, an editor or the phone
app is a person's; `codex_exec`, an SDK or an app-server client is a program's, so its prompts are the
launcher's. An app-server client sends its own name, and Codex repeats that name at the end of the
agent string: `<name>/<Codex version> (…) … (<name>; <client version>)`. The first prompt of a session that `mike spawn`, a fleet or temet-work started is the
launcher's as well. The session's `kind` follows from the same facts (`interactive`, `print`,
`stage`, `fleet_seat`); `codex` is the kind of a session about which nothing but its runtime is known.

## Lessons

Lessons need the `mod_lesson_delivery` toggle (on by default) and the **Inject lessons** setting, as in a session with the
tether mod; the memory topics need the `recall_injector` toggle.

A typed or launched prompt is asked for at the shared path a client with the tether mod uses
(`api::lesson_delivery::for_prompt`), before the request goes on. So the same lessons are eligible, the
decision model answers the same questions (`lesson_supply`), the same share is let through, and
nothing the session holds is given again. The answer also holds the project's memory topics and the
work thread's card, and the topics the last answer asked for with `<mem:recall …/>`. The wait ends
after three seconds, as in tether; the prompt then goes on without lessons.

Codex sends its own history with every request, and that history never holds what mike added.
`responses_capture/lessons.rs` therefore keeps the text under the id of the prompt's item (memo kind
`codex_context`) and puts it behind that item in every later request. The bytes and the place stay
the same, so the provider's prompt cache still matches.

When a prompt with lessons is gone from the history, after a compaction or a step back, mike records
a new context for the session (`state.session_context_reports`, reporter `proxy`). Its lessons can
then be given again.

The row of the prompt gets `memory.supplied_items` and `memory.lesson_injections`, so the
`supply_verdict` pass judges whether a lesson helped.

An answer that ends a turn is read for `<mem:update …>` tags, as Claude's is. The phrase analyzers
run on every answer, and `diagnostic_phrase` drops what they matched by mistake.

mike's prompt assistant can run on Codex. Its requests are captured and get no lessons, mail or
reminders, as when it runs on Claude. With `prompt_assistant.capture` off, it starts Codex with an
empty `openai_base_url`, so its requests go straight to OpenAI.

What does not apply to Codex:

- `weasel_after` judges an answer that mike cut while it streamed. mike never cuts or rewrites a
  Codex answer.
- `blocked_dialog` reads a Claude Code dialog in a terminal pane.
- The lessons for a subagent, which mike adds to the first request of a Claude Code agent. A Codex
  subagent is a thread of its own, and mike opens no turn for it.

## Observed wire behaviour (codex-cli 0.167.1, `codex exec`, local stub upstream)

| Route | Requests seen | Body |
|---|---|---|
| API key (`CODEX_API_KEY`) + `openai_base_url` | `GET /v1/responses` WebSocket upgrade (prewarm, then turn), then on 426 `POST /v1/responses` | plain JSON |
| ChatGPT login + `openai_base_url` | `GET /v1/models?client_version=…` (×4), WebSocket upgrade, then on 426 `POST /v1/responses` | `content-encoding: zstd` |
| `OPENAI_BASE_URL` env var only | not honoured: Codex called `https://api.openai.com/v1/responses` | — |

`openai_base_url` therefore redirects both auth routes' model calls, and the ChatGPT route's
model list, in this version. It does not redirect login, token refresh or telemetry calls.

## Uncaptured paths (flagged, not hidden)

- **WebSocket Responses transport.** Refused rather than relayed; frames over a WebSocket are
  never captured. If a future Codex stops falling back to HTTP, its turns fail visibly
  instead of passing uncaptured.
- **Mike down for more than 15 seconds.** The sidecar sends Codex's requests to OpenAI and logs each one.
- **The sidecar itself down.** Codex cannot reach its address and fails; nothing falls back. The
  service manager restarts the sidecar.
- **Codex without the setting.** A Codex home other than `~/.codex` that has no route, a
  `-c openai_base_url=…` of its own, `--ignore-user-config`, or a session that started before the
  setting was written. It goes straight to OpenAI. With `HTTPS_PROXY=:9987` its CONNECTs to
  `api.openai.com` and `chatgpt.com` are blind tunnels, which the sidecar logs at `warn`
  (`proxy-forward/src/connect.rs`). Mike's own `codex exec` side calls use `--ignore-user-config`
  and so are never captured as sessions.
- **Non-model calls** (auth refresh, `chatgpt.com` analytics, plugin and MCP traffic) do not use
  `openai_base_url` and are not captured.
- **Compressed bodies.** Complete zstd payloads are decoded for storage, with the original
  headers and stored encoding recorded separately. The upstream receives the original bytes
  when no context is injected, or the separately captured identity JSON when it is.
  Invalid or unsupported encoding falls back to retaining the encoded body and a decode error.

## Combinations not exercised on this machine

- API key against the real OpenAI upstream: no `OPENAI_API_KEY` here; the API-key route was run
  only against a local stub.
- ChatGPT login against the real `chatgpt.com` through mike: not run by the tests (they use a
  local stub); the redirect itself was observed live with a stub upstream.
- Retries after a mid-stream upstream failure, response compression from the real upstream,
  and app-server turns were not part of the original wire probe. Native TUI idle queue
  consumption with `--no-daemon` was subsequently verified on 0.171.0 and 0.172.0
  against an isolated stub on 2026-11-24; queue success is not a mail receipt.
- Correlation of a WebSocket continuation (`previous_response_id` over one socket): impossible
  while WebSockets are refused.
