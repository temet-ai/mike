---
title: Features
status: active
created: 2026-07-08
updated: 2026-11-15
summary: What the web UI shows, and the complete table of optional features — what each does, whether it rewrites traffic or sends captured text off the machine, its default, and where to turn it on.
---

# Features

This is the day-2 guide: the stack is up (see [`GETTING_STARTED.md`](GETTING_STARTED.md)), Claude
Code is pointed at `http://localhost:9988`, and you want to know what the web UI shows you and
what mike can do to your traffic. For design rationale see [`ARCHITECTURE.md`](ARCHITECTURE.md);
for the full request lifecycle see [`REQUEST_FLOW.md`](REQUEST_FLOW.md).

**A fresh install captures, forwards, analyses and maintains local state.** Defaults vary by
feature; use the Default column and the [delivery exceptions](#things-that-are-not-feature-toggles)
below rather than assuming every feature is off. An install that
already has settings stored keeps them — a stored value always wins over the code default, and
a default change never rewrites stored values, so upgrading does not silently change what mike
does to your traffic.

## Using the web UI

Open <http://localhost:9990/> once the stack is up.

The UI is organised around **sessions** — Claude Code runs in sessions, and the UI groups
requests the same way:

- **Sidebar** — projects, with sessions nested underneath. Click a session to load it.
- **Session timeline** (`/sessions/[sessionId]`) — the conversation as a sequence of
  human-prompt / assistant-response pairs, in time order, newest turn anchored to the bottom.
- **Session context panel** — the system prompt that was in effect for the session.
  Collapsible, persisted locally.
- **Request detail** (`/sessions/[sessionId]/requests/[requestId]`) — headers, params, request
  body, response body, diagnostics, and the session-level system prompt, as separate
  collapsible cards.
- **Analysis dashboard** (`/analysis`) — aggregates analyser hits by category and pattern. With
  persistence on (the default) this queries Postgres directly; it falls back to the in-memory
  store's own diagnostic stats only when persistence is disabled.

Other surfaces: `/projects`, `/prompts`, `/tools`, `/agents`, `/memory`, `/comms`, `/fleet`,
`/steering`, `/filter/workbench`, `/diagnostics/memory`, `/diagnostics/agent-dispatches`, and
`/help` with its guides. Settings live at `/settings` with sub-pages for `assistants`,
`embedding`, `flagging`, `history`, `integrations`, `setup`, `steering` and `workers`.

The page updates live via WebSocket as new requests come through.

## Response analysis and optional diagnostic reminders

Every response, streaming or not, runs through a closed set of 19 regex patterns across five
categories (`JustifyingShortcuts`, `DeflectingBlame`, `AvoidingWork`, `FakingUnderstanding`,
`Overselling`) at `ResponseComplete` time. Hits are attached to the request as diagnostics and
shown in the request detail view and the `/analysis` dashboard. The analyser itself only
records findings. If the `reminders` toggle is enabled,
`RemindersStage` can turn available prior-request findings into a `<system-reminder>` on a
later primary request. Diagnostic reminders do not wake an idle Remote Control session
(`crates/mike-features/src/injection/policy.rs`).

This is governed by its own `analysis.*` settings rather than a feature toggle. It is purely
local — no text leaves the machine for it.

## Optional features

Rows in the first three tables below are off unless the Default column says otherwise; the
tables after them list the switches that ship on. "Rewrites traffic" means the bytes
mike forwards to Anthropic, or the bytes the client receives, differ from what the other side
sent. "Sends text out" means captured conversation text is transmitted to a service other than
`upstream_url`.

Turn any of these on at <http://localhost:9990/settings>. The feature toggles are also readable
and writable over REST (`GET /api/settings/features`, `PATCH /api/settings/features/{key}`);
the finer-grained settings use `PATCH /api/settings/{key}`.

### Three starting points: `mike features`

`mike features watch-only | recommended | everything` sets every switch at once through the
running proxy, reads them back and reports any that differ. It is the command behind the setup
wizard's features step, and the wizard starts on **recommended**.

| Choice | What it sets |
|---|---|
| `watch-only` | Every switch at its default. The switches that rewrite requests or send captured text to another service are off. |
| `recommended` | Default toggles plus `recall_injector`, `agent_lessons`, `reminders` and `reminders.inject_lessons`. In builds after alpha.5 containing code-findings delivery, also enables `code_findings`, `change_record` and `code_scan`. Lesson, diagnostic and code-finding context goes to Anthropic on the session's next request; nothing is pushed to an idle session. |
| `everything` | Every switch in the table of switches, including the ones that call a model and the ones that rewrite requests, plus `reminders.inject_lessons`. The ones that call a model do nothing until a provider is set up (`mike setup models`). |

The proxy keeps switch settings in its database, so the command needs persistence on. When the
proxy is not running, the choice is saved as `setup_features` in the per-user config file and the
proxy applies it once, then removes the key, at its next start. Presets cover feature toggles
and `reminders.inject_lessons`, not every setting: they leave filter rules and separately
configured embedding and reranking settings alone (`crates/mike-setup/src/feature_presets/plan.rs`).

### Rewrites what mike forwards to Anthropic

| Feature | Toggle / setting | Default | What it does |
|---|---|---|---|
| Diagnostic reminders | `reminders` | off | Appends a `<system-reminder>` built from the diagnostic findings on the previous request. |
| Recall injection | `recall_injector` | off | Appends a `<system-reminder>` of topic-matched lessons read from Postgres. Reads the database only; no network call unless embeddings are also on. |
| Code findings | `code_findings` | off | After alpha.5: adds one grouped note of recent findings from recorded edits to the originating session's next request; nothing is pushed and no session is woken. New scans need `change_record` and `code_scan`. See [`CHANGE_RECORD.md`](CHANGE_RECORD.md#mike-code-scans). |
| Session lessons | `reminders.inject_lessons` (setting) | off | Selects relevant project and shared lessons for primary conversation turns, up to `reminders.max_lessons_to_inject` (default 5); appends eligible content and suppresses repeats. It is not a guarantee that every stored lesson appears on the first turn. |
| Agent lessons | `agent_lessons` | off | Appends persona-scoped lessons on subagent turns. |
| Self-identity reminder | `self_identity_reminder` | off | Appends a self-identity `<system-reminder>` on primary turns. |
| Mailbox redelivery | `mailbox_redelivery` | off | Re-injects cross-session mailbox messages that were delivered but not consumed. |
| Steerer injection | `steerer` | off | Runs the steerer fleet, which watches sessions for goal and anchor drift and queues `<system-reminder>` blocks for the next turn. **Also sends text to its configured model provider** — see below. |
| Repeated notices | `repeated_notices` | off | Claude Code adds a notice to every message another session pushes to a session ("This came from another Claude session …") and to every mike channel message that arrives mid-turn ("IMPORTANT: This is NOT from your user …"), and it closes every message the operator sends while the session is working with one sentence ("This is how Claude Code surfaces messages the user sends mid-turn …"). With this on, a session is sent each of the three once: the first copy stays and later copies are removed from the **forwarded** body, wherever Claude Code put them (system text, user text, or the reminder blocks after a tool's output). The captured copy keeps the original bytes. A session picks the switch up when it starts; a session that is already running picks it up when the proxy next restarts. |
| Read deduplication | `compression_dedup.enabled` (setting) | off | Replaces duplicate Read/`cat` tool-result content in the **forwarded** body. The captured copy keeps the original bytes, so what mike stores and what Anthropic received differ. |
| Prompt compositions | `composition_enabled` (boot config) | off | With a composition in `template` mode, splices the composition's blocks into `system[]`. `observe` mode records the prompt identity without changing bytes; `replace` mode is not implemented and falls back to passthrough. |
| Reminder-on-token | `reminder_on_token` | off | **Read the caveat below** — this stage changes the body whether the toggle is on or off, when a hook sentinel token is present. |

Session lesson selection is implemented in `crates/mike-lessons/src/reminders/session_lessons.rs`
and `crates/mike-lessons/src/lesson_worker/relevance.rs`. With recall enabled, some lessons are
represented by a topic catalogue rather than their full content. When the mod serves lessons,
`crates/mike-features/src/reminders/stage.rs` can leave the request alone to avoid duplicate delivery.
Verify actual content and its delivery record using the [memory walkthrough](user-guide/memory.md).

### Changes what the client receives

| Feature | Toggle / setting | Default | What it does |
|---|---|---|---|
| Weasel intercept | `weasel_intercept` (plus a non-empty `weasel_intercept_forbidden_words`) | off, and the word list is empty | Watches a streamed response as it passes, holding back only the newest few characters of text. If a forbidden word completes, the reply is cut before it, mike re-asks `upstream_url` with a correction prompt, and the corrected answer continues the same message. No part of the word reaches the client; the text before it already has. A buffered (non-streamed) response is not scanned, and that is recorded. |

### Sends captured text off the machine

Model jobs use their configured provider. The OpenRouter route requires
`MIKE_STEERER_OPENROUTER_API_KEY` or `OPENROUTER_API_KEY`; jobs routed to `claude/` or
`codex/` instead use that tool's sign-in (`crates/mike-base/src/llm/model_ref.rs`). The key column
below describes the OpenRouter route. Embedding and reranking use their own configured
endpoints, which are local by default.

| Feature | Toggle / setting | Default | OpenRouter route needs key | What is sent, and where |
|---|---|---|---|---|
| Steerer fleet | `steerer` | off | yes | Prompts, assistant text, tool-call summaries and trajectory digests, to its configured provider (`openrouter.ai` for the OpenRouter route). |
| Turn judge | `judge_worker` | off | yes | Each turn's user prompt plus the final assistant text. |
| Session judge | `session_judge` | off | yes | A record of the whole session: each turn's prompt, how it stopped and what mike saw it do, plus recaps, supplied lessons, promises and directives. |
| Turn guard | `turn_guard` | off | yes | At each turn end and after quiescence, the turn's closing text, its dossier facts and (with `guard.calibration.input_mode = live`) a calibration block, to four guard questions. Every question starts in `shadow`: rows are recorded, nothing is delivered. A question the operator promotes to `append` or `wake` delivers a nudge, which changes traffic. |
| Semantic context | `semantic_context` | on, loopback only | no | Operator-turn prompts, endings and anchors, to the registered embedder. Each call is refused unless the embedder URL is loopback, so nothing leaves the machine without an operator changing the embedder. |
| Verifier input budget | `steerer.verifier.input_budget` (setting) | `verifier-input-v1` | yes | Narrows what the already-enabled verifier sends: each section of its message is capped and older tool calls are listed as counts. `uncapped` sends everything. It enables nothing by itself. |
| Verifier replay | `mike verifier-replay --execute` (subcommand) | dry run | yes | Rebuilt past verifier inputs for the chosen arm, to OpenRouter, only with `--execute --out`; spend stops at `--max-usd` (default 15). |
| Refocus steerer | `steerer.refocus.enabled` (setting) | off | yes | Part of the steerer fleet; injects grounding messages on anchor drift. |
| Lesson-relation detection | `lesson_relations.enabled` (setting) + the `mike detect-lesson-relations` subcommand | off | yes | Stored lesson text, to a proposer model and an adjudicator model. |
| Embeddings | `embedding.enabled` | off | no | Lesson bodies, operator-turn chunks, session overviews and recall queries, to `embedding.url`. The default URL is `http://127.0.0.1:7997`, which is local — but the URL is operator-settable at runtime, and a remote or hosted one means the text leaves the machine. |
| Reranking | `rerank.enabled` | off | no | Search queries and candidate passages, to `rerank.url` (`http://127.0.0.1:11435` by default). A server on another machine receives that text; see `crates/mike-base/src/analysis/rerank/service/attempt.rs`. |
| Trace export | `otel_endpoint` (boot config) | unset | no | Tracing spans to your OTel collector. mike's spans carry ids, sizes and counts; no prompt or response body was found on a span attribute. |

Every OpenRouter call's full outbound body is recorded in the `llm.calls` table, so the
database is also the audit log of what was sent.

### Local features that are on by default

These do not rewrite model traffic by themselves. Embedding work and database resync use
the configured embedding and database endpoints, which can be remote.

| Feature | Toggle | What it does |
|---|---|---|
| Lesson worker | `lesson_worker` | Consolidates and garbage-collects stored lessons. Calls the embedding service when embeddings are enabled; otherwise entirely local. |
| Memory harvester | `harvester` | Parses `<mem:update>` tags out of completed turns and writes the lessons to Postgres. No LLM call. |
| Database resync | `db_resync` | Drains rows written to the local fallback database back into the primary. See [`LOCAL_DB_FALLBACK.md`](LOCAL_DB_FALLBACK.md). |
| Code scans | `code_scan` | After alpha.5: local ast-grep scans of recorded edits; inert without default-off `change_record`. Findings delivery is separately gated. |
| Retention sweep | `retention_sweep` | Periodically deletes sessions older than `default_ttl` (365 days). |
| Channel-link sweep | `channel_link_sweep` | Maintains the Remote Control channel↔session links. |
| Workspace capture registration | `workspace_capture_registration` | Registers observed sessions in the workspace roster used for cross-session messaging. |
| Fleet auto-start | `fleet_auto_start` | Starts a fleet as soon as its definition is complete. Off, it waits for `mike fleet start`. |
| Prompt assistant | `prompt_assistant` | The prompt assistant; its sign-in and limits are on `/settings/assistants`. |
| Semantic context | `semantic_context` | On, but each call is refused unless the embedder URL is loopback (see the table above). |
| tether serves self-identity | `client_serves_self_identity` | When a client such as the tether mod supplies a session's identity note, mike stops adding its own for that session. |
| Launch brief | `launch_brief` | Delivers a spawned session's long brief as mail from mike, kept as its session note. Off, the brief is written to a file the session is told to read. |

### Local features that are off by default

These are local like the ones above, and ship off so a deploy changes nothing until the operator switches them on after deploy.

| Feature | Toggle | What it does |
|---|---|---|
| Dossier builder | `dossier_builder` | Builds `memory.turn_facts` for each closed operator turn from captured data: the operator's next genuine message, where sidecar text starts, how the turn ended, checks run and session class. No LLM call and no HTTP request. |
| Change record | `change_record` | Keeps one record of what happened in each checkout a session works in: file changes with the session that made each and the content before, commits, pushes, checks, verdicts, notes, mail and briefs, each with its paths. Fed by file notifications from the operating system, with a slow backstop. Lets `what_changed` answer without git. No LLM call and no HTTP request; nothing leaves the machine. See [`CHANGE_RECORD.md`](CHANGE_RECORD.md). |
| Change record lines | `change_record_tail` | Adds at most twelve lines under `since_you_last_looked` to the answers of `fleet_commit`, `fleet_check`, `write_session_note` and `send_session_message`, and to the first request of a turn as a reminder, saying what others changed in the files the session owns or has read. Needs `change_record`. With it off the answers are unchanged. |
| Directive proposer | `directive_proposer` | Proposes standing directives from directives the operator restated across sessions and hand-backs he confirmed, by SQL over captured data. Proposals wait on `/memory`; nothing is injected. No LLM call and no HTTP request. |

Also off by default, and described on the settings page (`featureCopy.ts`):

| Toggle | What it does |
|---|---|
| `workspace_briefing` | Adds the session's peers and its own name, role and goal to its requests. |
| `native_peer_mail` | Delivers mail from another session the way Claude Code delivers a message from one of your other sessions. Off, mail arrives as a mike channel message. |
| `mod_lesson_delivery` | Lets the mike mod (tether) add lessons when a prompt is sent; mike adds none to a session whose client asks for them. The comparison with mike adding them ended on 2026-11-17. |
| `judge_lessons` | A further judging job that calls a model; it sends captured text to your provider when on. |
| `client_serves_*` (ten switches other than `client_serves_self_identity`) | Each tells mike to stand aside for one stage on a session when a client such as tether does that stage itself. |

## Things that are not feature toggles

Four behaviours do not appear in the toggle list and are worth knowing about.

**Filter rules and lazy sections have no toggle.** Their only gate is whether you have authored
a rule that matches the project. If you have, the rule rewrites the `system[]` blocks of the
outbound request; the first-turn rewrite is captured and re-applied to every later turn of the
session until the ruleset fingerprint changes. Manage them at `/filter/workbench` or through
the `*_filter_rule` MCP tools. No rules means no rewrite.

**`reminder_on_token` changes the body in both positions.** The stage always runs. When a hook
sentinel token is present in the request, the toggle *on* replaces that block with a resolved
`<system-reminder>`, and the toggle *off* still strips the token block. It is fully inert only
when no such token is present — which is the case unless you installed a hook that emits one.

**The steerer drain is not gated by the `steerer` toggle.** The drain runs on primary and
first-primary turns, including queued mailbox deliveries.
The `steerer` toggle still gates steerer-origin reminders, along with enrolment and freshness
checks; it does not disable an explicitly queued mailbox message. The drain itself makes no
model call: steerers are judged in the background, and a verdict that fires is queued for the
next drain.

**Out-of-band delivery is source-specific.** When a session has a live Remote Control
channel, an eligible steerer, mailbox or code-findings message can be pushed into that stream instead of
being spliced into the next `/v1/messages` body. That delivery leaves the captured request
bytes unchanged (`DeliveredOutOfBand`). Lessons, recall, diagnostic reminders, self-identity
and workspace briefings cannot wake a session; they remain request context. The source policy
is `crates/mike-features/src/injection/policy.rs`, enforced by `crates/mike-features/src/reminders/mod.rs`.

## See also

- [`SECURITY.md`](SECURITY.md) — the trust boundary, and how to confirm nothing is enabled
- [`GETTING_STARTED.md`](GETTING_STARTED.md) — stand up the stack before using any of the above
- [`CONFIGURATION.md`](CONFIGURATION.md) — boot configuration and every `MIKE_*` variable
- [`REQUEST_FLOW.md`](REQUEST_FLOW.md) — the runtime request flow across both binds
- [`ARCHITECTURE.md`](ARCHITECTURE.md) — design rationale for each mechanism above
