---
title: System map
status: active
created: 2026-11-06
updated: 2026-12-29
summary: The one page to read first. Everything mike can do, where each ability lives in the code, which surface exposes it (CLI, REST, MCP, web UI, terminal UI), its default, and which doc goes deeper.
---

# System map

This is the entry point for a reader, human or model, who has just pulled the
repository and wants a complete and accurate read of the system. It was derived
from the code on the date above, not from the other docs. Every claim names the
file that proves it, and the [verification](#verify-this-page) section lists the
commands that print the authoritative lists, so a stale line here is cheap to
catch.

Reading order: this page, then [`ARCHITECTURE.md`](ARCHITECTURE.md) for the
reasons, [`REQUEST_FLOW.md`](REQUEST_FLOW.md) for one turn end to end,
[`FEATURES.md`](FEATURES.md) for every switch, and the
[docs index](#documentation-index) at the end for the rest.

## What mike is

mike is a reverse proxy for Claude Code's traffic to `api.anthropic.com`. It
records every request and response on your machine, shows them in a web UI,
lets Claude Code query that history over MCP, and can (only when switched on)
change what is sent and what comes back: lessons from earlier sessions, a nudge
when a session drifts, a rewrite of the system prompt, repeated file reads replaced by a note.
It also starts and coordinates Claude Code sessions (spawn, fleets, mail, work
threads) and runs a learning loop that turns corrections into lessons and
skills.

Three invariants hold everywhere:

- **Capture is the original bytes.** Every mutation stage changes the
  forwarded body; the stored copy is what the client sent
  (`crates/mike-features/src/proxy/engine/capture_register.rs`).
- **A fresh install only forwards.** Every stage that rewrites traffic or sends
  captured text to another service is off by default; what is on by default is
  local maintenance (`crates/mike-base/src/feature_toggles/mod.rs`,
  [`FEATURES.md`](FEATURES.md)).
- **No general login boundary, loopback only.** Local processes can read captures
  and change ordinary settings. Some sensitive routes require tokens, including Wright's
  operator actions, but this is not a multi-user permission model. Remote binds are refused unless an
  `unsupported_*` override is set ([`SECURITY.md`](SECURITY.md),
  [`LOCAL_ACCESS.md`](LOCAL_ACCESS.md)).

## Processes, binaries and ports

| Process | Bind | Binary / source | Role |
|---|---|---|---|
| Proxy | `127.0.0.1:9988` | `mike serve` (`crates/mike-features/src/proxy/`) | Accepts `/v1/*` and `/v2/*`, runs the pipeline, forwards to `upstream_url`, captures. |
| Inspect API | `127.0.0.1:9989` | same binary (`crates/mike/src/api/`) | `/api/*` REST and `/api/ws`. Read by the SPA and `mike-mcp`. |
| Web UI | `127.0.0.1:9990` | same binary serves the built SPA; `vite dev` in a checkout (`frontend/`) | SvelteKit single-page app, SSR off. |
| Forward sidecar | `127.0.0.1:9987` | `proxy-forward` (`crates/proxy-forward/`), also `mike forward` | HTTPS MITM forward proxy so Claude Code keeps Remote Control while mike captures; fails over to Anthropic while mike restarts. |
| MCP companion | stdio | `mike-mcp` (`crates/mike-mcp/`) | Used by Claude Code and managed Codex sessions; talks HTTP to the inspect bind. Never links `mike` as a library. |
| Prompt assistant | `127.0.0.1:9985` | `services/prompt-assistant/` (Node) | Rewords captured system prompts with the Claude Agent SDK or Codex. The page reaches it through mike at `/api/assistant/*` (`crates/mike-features/src/api/prompt_assistant.rs`), from this machine only. Backend of `/settings/assistants`. |
| Terminal UI | tty | bare `mike` on a terminal (`crates/mike-setup/src/tui/`) | Home, config, setup wizard, start/stop, sessions, requests. Bare `mike` off a tty runs `serve`. |
| Database | `:6666` owned Docker, `:5440` dev capture DB, `:6667` test DB | PostgreSQL 19 with pgvector (`crates/mike-setup/resources/postgres19.Dockerfile`) | Primary store. Memory-only "trial" mode exists. |
| Claude Code mods | in Claude Code | `mods/` | Panes, status line, chips and skills inside Claude Code (`mike`, `fleet-comms`, `mike-mail`, `mods`, `thread`). Where tether is installed, only `fleet-comms` is. |
| Dev-only | `:6006` Storybook | `scripts/systemd/mike-stack-*.service.in` | Started with `systemctl --user start mike-stack-storybook`, never by `scripts/start-proxy.sh` or a release install. |

Installed services: `mike service install` writes `mike.service` and
`mike-forward.service` (systemd user units) or `ai.temet.mike.proxy` and
`ai.temet.mike.forward` (launchd) (`crates/mike-setup/src/service/`).

## Verify this page

These print the lists this page summarises. Prefer them over any doc when they
disagree.

| What | Command or file |
|---|---|
| CLI command tree | `mike --help`, `mike <cmd> --help`; `crates/mike/src/cli.rs` and `crates/mike/src/config/subcommands/mod.rs` |
| MCP tools and profiles | `mike-mcp list-tools --core --json`, `--full --json`; `crates/mike-mcp/src/tools/catalogue.rs`, `crates/mike-mcp/src/profiles.rs` |
| REST routes | `crates/mike/src/api/manifest/*.rs` (one file per area, each route with its MCP coverage) |
| Pipeline stage order | `pipeline::STAGE_ORDER` in `crates/mike-features/src/pipeline/mod.rs` |
| Parts: features that declare their own settings, toggles, jobs and routes | `crates/mike/src/parts.rs` lists them; each has a `part.rs` ([ADR 0005](adr/0005-parts.md)); check: `scripts/cx nextest run -p mike parts::` |
| Feature toggles and defaults | `crates/mike-base/src/feature_toggles/mod.rs`; live: `GET /api/settings/features` |
| Presets | `crates/mike-setup/src/feature_presets/plan.rs` |
| Background workers | `crates/mike/src/serve/workers.rs` (one `spawn_*` per worker); the expected names per machine: `crates/mike/src/serve/worker_specs.rs` (`WORKERS`, one `scheduled_job:<job>` per job, and the parts' jobs); live: `state.workers` and `state.worker_roles`, `/api/health` `state.workers` and `state.roles`, `mike doctor` |
| Scheduled jobs | `crates/mike/src/scheduled_jobs/jobs.rs`; live: `GET /api/scheduled-jobs`; the report of a run that did not end well: `GET /api/scheduled-jobs/runs/{id}/report` |
| Web UI routes | `frontend/src/routes/` (file routing); nav in `frontend/src/lib/components/shell/DestinationNav.svelte` |
| Boot config and env | `mike print-config`; `crates/mike-base/src/config/schema.rs`, `config/proxy_config_defaults.rs` |
| Runtime settings | `GET /api/settings`; `crates/mike-base/src/settings/meta_*.rs` |
| Schema | `crates/mike-base/src/store/persistence/migrations/`; [`SCHEMA.md`](SCHEMA.md) has a section per table |
| User guide vs CLI | `crates/mike/tests/cli/user_guide.rs`, `scripts/check-user-guide --complete` |

## Capabilities

Each row: what it does, where the code is, which surfaces expose it, its
default, and the doc that goes deeper. "Session toggle" means a new session
freezes the value at its first request; "global" means it applies live.

### Capture and inspection (always on)

| Capability | Code | Surfaces | Doc |
|---|---|---|---|
| Capture every request and streamed response, one write per request (id reserved on accept, the full row INSERTed once on completion or abort) | `proxy/engine/`, `sse/tee.rs`, `store/persistence/` | UI `/sessions/<id>`, `/sessions/<id>/requests/<id>`; REST `/api/requests/*`; MCP `list_requests`, `get_request`, `get_request_body`, `get_response_body`, `get_accumulated_text` | [`REQUEST_FLOW.md`](REQUEST_FLOW.md) |
| Record what changed before forwarding (transformation manifest, sent body) | `pipeline/`, `store/persistence/` | REST `/api/requests/{id}/manifest`, `/body/request_sent`; MCP `get_request_sent_body`, `get_request_transformation_manifest` | [`REQUEST_FLOW.md`](REQUEST_FLOW.md) |
| Group requests into sessions, projects, operator turns and agent dispatches | `store/`, `agents/`, `capture/` | UI `/`, `/projects`, `/sessions`, `/agents`, `/diagnostics/agent-dispatches`; MCP `list_sessions`, `get_session`, `get_session_overview`, `list_operator_turns`, `list_agent_dispatches` | [`OPERATOR_TURN_ATTRIBUTION.md`](OPERATOR_TURN_ATTRIBUTION.md) |
| Say who wrote each prompt: a person, the program that runs the session, a peer or the harness (#696) | `crates/mike-base/src/wire/genuine/`, `store/persistence/opening_launch.rs`, `store/persistence/turn_lifecycle/` | `memory.operator_turns.opened_by`, `prompt_kinds.classifications`; UI prompt-kind badge on `/sessions/<id>`; `mike dossier-backfill --stage classify`. Verify, must be 0: `select count(*) from memory.operator_turns t join requests.requests r on r.id = t.start_request_id where t.created_at > now() - interval '1 day' and t.opened_by = 'operator' and exists (select 1 from jsonb_array_elements(r.request_headers) h where lower(h->>0) = 'user-agent' and h->>1 like '%sdk-cli%')` | [`ARCHITECTURE.md`](ARCHITECTURE.md#who-wrote-a-prompt-temet-aimike696) |
| Live updates over WebSocket (text deltas, tool use, row changes, steering fired) | `api/ws.rs`, `store/models/proxy_event.rs`, `change_feed/`, `db_listener/` | `GET /api/ws` | [`ARCHITECTURE.md` §13](ARCHITECTURE.md#13-web-ui-architecture) |
| Text search over bodies and conversations; tool-error feed; file-write collisions | `api/handlers/`, `store/persistence/` | UI `/tools`, search box; MCP `find_text`, `search_session_content`, `list_tool_errors`, `list_file_writes` | user guide [reading-sessions](user-guide/reading-sessions.md) |
| Flag weak answers: 19 regex patterns in 5 categories, local only | `analysis/` | UI `/analysis`, `/settings/flagging`; REST `/api/diagnostics/*`; MCP `diagnostic_stats`, `diagnostic_findings` | [`FEATURES.md`](FEATURES.md#response-analysis-and-optional-diagnostic-reminders) |
| System prompt classes, versions, volatile lines and anomalies | `compose_prompt/`, `store/persistence/` | UI `/prompts/*`; REST `/api/prompts/*`; MCP `list_prompt_compositions`, `list_prompt_anomalies` | [`ARCHITECTURE.md` §4.4](ARCHITECTURE.md#44-prompt-composition) |
| Session notes, goals and time spent | `api/handlers/`, `work_items/` | MCP `write_session_note`, `list_session_notes`, `set_session_goal`, `get_time_spent` | [`MCP_BRIDGE.md`](MCP_BRIDGE.md) |
| Remote Control capture through the sidecar, with out-of-band injection into a live channel | `proxy/remote_control/`, `crates/proxy-forward/` | `mike claude-code route sidecar`, `mike forward` | [`FORWARD_PROXY_WEBSOCKET_UPGRADE.md`](FORWARD_PROXY_WEBSOCKET_UPGRADE.md), [`INJECTION_TRUST.md`](INJECTION_TRUST.md) |
| Health, capabilities, stats, metrics, DB cost, memory pressure. `/api/health`'s status and `/api/capabilities`' session-affecting rows come from one rule, `mike_state::alerts::evaluate` (degraded exactly when a fact with `affects_sessions` is degraded or inert), over the `state.mike_now` / `state.worker_roles` cache and this process's probes; `/api/health` adds a `state` object. A job or worker that keeps failing the same way is one notice (`mike_state/failing.rs`; verify with `docs/measurements/repeated-failures.sql`) | `api/handlers/health/` (`facts.rs`, `state_section.rs`, `database_row.rs`), `crates/mike-base/src/mike_state/`, `metrics/`, `db_cost/`, `memory_cap/` | REST `/api/health`, `/api/capabilities` (each row has `affects_sessions`), `/api/stats`, `/api/metrics`, `/api/db-cost`; MCP `get_stats`; `proxy://status` resource. Verify: `curl -s localhost:9989/api/health \| jq '.status, .state.alerts, .state.settings'` | [`CAPTURE_OUTAGES.md`](CAPTURE_OUTAGES.md), [`CAPTURE_RETAINED_BYTES.md`](CAPTURE_RETAINED_BYTES.md), [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-mike-state-records-what-each-running-mike-has-loaded-runs-and-depends-on) |

### Change what is sent: the outbound pipeline

Stages run in this order on every captured request (`pipeline/mod.rs`
`STAGE_ORDER`; `proxy/engine/mutation_stages.rs`). Earlier injections are
replayed first so the prompt cache prefix stays stable (`injected_replay/`).
"Own lane" is a primary turn with no subagent id.

| # | Stage | Gate (default) | What it does | Doc |
|---|---|---|---|---|
| 1 | Filter rules | a rule matches the project (none shipped) | Rewrites `system[]` blocks by authored rules; the first-turn rewrite is replayed on later turns | user guide [filters](user-guide/filters.md) |
| 2 | Reminder on token | `reminder_on_token` (off); always strips the sentinel | Replaces a hook sentinel with a resolved reminder | [`FEATURES.md`](FEATURES.md) |
| 3 | Lazy sections | lazy filter rules exist | Replaces prompt sections with stubs the model can expand | [`ARCHITECTURE.md` §4.2](ARCHITECTURE.md#42-lazy-prompt-sections) |
| 4 | Recall injector | `recall_injector` (off) | Topic-matched lessons from the database | user guide [memory](user-guide/memory.md) |
| 5 | Session lessons | setting `reminders.inject_lessons` (off), own lane | Relevant project and shared lessons on primary conversation turns, up to the configured limit, and none when no match is likely to be used (`crates/mike-base/src/lesson_cache/use_probability.rs`); suppresses repeated content (`crates/mike-lessons/src/reminders/session_lessons.rs`, `crates/mike-lessons/src/lesson_worker/relevance.rs`). The mod can serve them instead. Before changing what lessons are matched against, replay past corrections with `scripts/lesson-cue-replay/run`. | user guide [memory](user-guide/memory.md), [`IMPROVEMENT_LOOP.md`](IMPROVEMENT_LOOP.md) |
| 6 | Self identity | `self_identity_reminder` (off) | Who this session is | [`INJECTION_TRUST.md`](INJECTION_TRUST.md) |
| 7 | Workspace briefing | `workspace_briefing` (off) | Peers, own name, role and goal | [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md) |
| 8 | Agent lessons | `agent_lessons` (off), subagent turns | Persona-scoped lessons | user guide [memory](user-guide/memory.md) |
| 9 | Diagnostic reminders | `reminders` (off), own lane | Findings on the previous response as a `<system-reminder>` | [`FEATURES.md`](FEATURES.md) |
| 10 | Change record tail | `change_record_tail` (off) | What others changed in files this session owns | [`CHANGE_RECORD.md`](CHANGE_RECORD.md) |
| 10b | Code findings | `code_findings` (off), needs `code_scan` and `change_record` | ast-grep findings the session's own edit added, with the fix, in 14 languages plus the checkout's own rules; one grouped note on the next request, never a push; `GET /api/code-findings` | [`CHANGE_RECORD.md`](CHANGE_RECORD.md#mike-code-scans) |
| 11 | Git read hint | `change_record` (off) | Nudge to use `what_changed` instead of git | [`CHANGE_RECORD.md`](CHANGE_RECORD.md) |
| — | Steerer drain | not gated here; producers are | Delivers queued steerer interventions and mailbox messages, up to `mailbox_max_deliveries_per_turn` | [`STEERING_EXTENSION.md`](STEERING_EXTENSION.md) |
| 12 | Repeated notices | `repeated_notices` (off) | Sends each Claude Code boilerplate notice once per session | [`FEATURES.md`](FEATURES.md) |
| 13 | Read dedup | setting `compression_dedup.enabled` (off) | Replaces duplicate Read results | [`FEATURES`](FEATURES.md) |

tether serves the `mike_session_roster` tool from a session's first request; mike declares no tool of its own and answers it only through the `proxy-tools` routes tether calls ([`ARCHITECTURE.md` §4.7](ARCHITECTURE.md#47-client-served-stages-temet-aimike-private442)).

After the stages: prompt composition (`compose_prompt/`; `composition_enabled`
exists in config but the stage does not read it), a cache-scope tripwire
(`proxy/engine/guards.rs`), capture admission, then forwarding. Each
`client_serves_*` toggle (10 keys, all on) tells mike
to stand aside for one stage when the Claude Code mod does it itself
([`ARCHITECTURE.md` §4.7](ARCHITECTURE.md#47-client-served-stages-temet-aimike-private442)).

### Change what the client receives

| Capability | Gate (default) | Code | Doc |
|---|---|---|---|
| Weasel intercept: cut a streamed answer before a forbidden word, re-ask with a correction, continue the same message | `weasel_intercept` (off) and a non-empty word list | `weasel_intercept/`, `proxy/response/streaming.rs` | [`ARCHITECTURE.md` §4.5](ARCHITECTURE.md#45-weasel-intercept) |
| Memory harvester: `<mem:update>` tags in a response become lessons | `harvester` (on) | `memory_harvester/`, `store/updater/harvester_hook.rs` | user guide [memory](user-guide/memory.md) |
| Out-of-band steerer or mailbox delivery into a live Remote Control channel; lessons, recall and other proxy context do not wake a session | a channel is linked and the source policy allows waking | `crates/mike-features/src/proxy/remote_control/inject.rs`, `crates/mike-features/src/injection/policy.rs` | [`INJECTION_TRUST.md`](INJECTION_TRUST.md) |

### Judge, steer and learn (background workers)

All workers are spawned by `serve/workers.rs` and need persistence. Apart from
Decisions, which asks mike's own model, the ones that call a model are inert
without an OpenRouter key
(`MIKE_STEERER_OPENROUTER_API_KEY` or `OPENROUTER_API_KEY`) or a configured
provider (`mike setup models`, `/api/llm/providers`). Every model call is
recorded in `llm.calls`.

| Worker | Gate (default) | Calls a model | What it does | Surfaces | Doc |
|---|---|---|---|---|---|
| Steerer fleet | `steerer` (off) | yes | Enrolled steerers watch sessions for goal and anchor drift and queue `<system-reminder>` interventions; refocus and pattern steerers. `steering_intake` records the operator's ask and queues one step per enrolled steerer | UI `/steering`, `/steering/<id>`, `/settings/steering`; REST `/api/steerers/*`; MCP `list_steerer_evaluations` | [`STEERING_EXTENSION.md`](STEERING_EXTENSION.md), user guide [steering](user-guide/steering.md) |
| Quiescence worker | always; its jobs by `steerer` and `judge_lessons` (off) | via its jobs | Runs the reply labeller (`reply_label`, with `steerer`) and the lesson proposer (`lesson_proposer` and a 60 s tick, with `judge_lessons`) | — | `quiescence_worker/` |
| Turn judge | `judge_worker` (off) | yes | Labels and verdicts per operator turn, and verdicts per turn a launching program opened (#696), under their own questions | UI `/sessions/labelling`, `/sessions/labelling/accuracy`; MCP `get_turn_verdicts`, `list_eval_labels`, `relay_label` | user guide [judge](user-guide/judge.md) |
| Session judge | `session_judge` (off) | yes | Outcome and quality per session | MCP `get_session_verdicts`, `list_eval_session_end_items` | [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-session-judge-per-session-outcomequality--issue-temet-aimike-private24) |
| Decisions | `decisions` (off); each point has a mode under Decisions (`decisions.<point>.mode`, default `on`) | yes: mike's own model (`local_answers.model`) at `local_answers.url`, without a key | Narrow typed questions at decision points; code supplies the facts and decides. Every call, whatever its outcome, is a `decisions.records` row; labels land in `decisions.outcomes`, each with its writer, from the hourly `decision_labels` worker ([`DECISION_LABELS.md`](DECISION_LABELS.md)); the `local_answers` worker (off until `local_answers.machine` names a machine) has a local model answer whether a turn was corrected, and `local_answers.decides` lets the turn judge take that answer; the `decisions_loop` job scores each point and files a finding on the `jev-decisions` work thread; the `decisions_health` wright check flags failures | UI `/decisions`; `mike decisions ask\|loop\|export\|import-replay`; REST `GET /api/decisions/points[/{point}[/records]]`, `GET /api/decisions/records/{id}`, `POST`/`DELETE /api/decisions/records/{id}/review`, `GET /api/decisions/retired`, `GET /api/decisions/model-runs`, `GET /api/decisions/export`, `GET /api/decisions/calibration`, `POST /api/decisions/moves`, `POST /api/fleets/{fleet}/seats/{session}/stop-facts`, `POST /api/sessions/{id}/mail/reply-link`; settings `decisions.*` | [`ARCHITECTURE.md`](ARCHITECTURE.md#18b-decisions), [`SCHEMA.md`](SCHEMA.md#domain-decisions) |
| Lesson workers | `lesson_worker` (on) | no (embeddings if enabled) | Three loops. `lesson_consolidation` embeds each project's new lessons and moves them to daily, and daily ones to long-term at night, one machine per project (`state.project_work`). `lesson_worker` does the installation's nightly upkeep and removes expired lessons on the machine that holds `lesson_upkeep`, and repairs vectors. `lesson_cache` refreshes the lessons sessions are given. Verify: `GET /api/projects/{project}/state` lists `work`, and `docs/measurements/project-work.sql` reports a period | UI `/memory`; REST `/api/projects/{project}/state`; MCP `record_lesson`, `list_lessons`, `delete_lesson` | [`SCOPED_WORK.md`](SCOPED_WORK.md#project-lesson-consolidation), user guide [memory](user-guide/memory.md) |
| Lesson proposer | `judge_lessons` (off) | yes | Proposes lessons from judged turns; proposals wait on `/proposals` and `/memory`. Its audience pass gives every active lesson an audience, `operator` or `any`; delivery gives `operator` and undecided lessons only to `interactive` and `unknown` sessions, so `stage` sessions and seats get only `any` lessons (#604). A lesson from an interjection has audience `stage_role` and goes only to sessions with the same launcher and role or stage (#697). What sessions found they had left out becomes a lesson when a second session, in any project, leaves out the same kind of step, and a shared one when they are of two projects (`finish_check_lessons.*`); `mike finish-check-lessons` shows what it would write. A method that a session proved is kept as a worked example (`lesson_proposer/techniques/`): found by a search at first, offered once a second, independent session proves it. Verify: `select audience, count(*) from memory.lessons where archived_at is null group by 1` | UI `/proposals`, `/skills`; REST `/api/directive-proposals`, `/api/skills/*` | [`IMPROVEMENT_LOOP.md`](IMPROVEMENT_LOOP.md), [`LEARNING_OPERATIONS.md`](LEARNING_OPERATIONS.md) |
| Dossier builder | `dossier_builder` (off) | no | `memory.turn_facts` per closed turn: next genuine message, how it ended, checks run | MCP `get_session_dossier`, `get_turn_facts`; `mike dossier-*` | [`ARCHITECTURE.md` §15](ARCHITECTURE.md#15-operator-turn-lifecycle) |
| Finish checks | none: a check is recorded when another program holds a session before it stops; needs `dossier_builder` | no | The dossier's facts step writes `memory.turn_facts.finish_check` per closed turn: `nothing` or `found`. The part `finish_checks` counts them by week and project and lists the finds. Verify: [`finish-checks.sql`](measurements/finish-checks.sql) counts the same over the captured requests | UI `/sessions/improvement` (What sessions had left out); REST `GET /api/improvement/finish-checks`; `mike dossier-backfill --stage facts` | [`ARCHITECTURE.md`](ARCHITECTURE.md#finish-checks) |
| Semantic context | `semantic_context` (on, loopback embedder only) | embedder | Semantic items, pattern tagging and grouping, drift | REST `/api/semantic/*`; MCP `get_semantic_*`; `mike semantic …` | [`ARCHITECTURE.md` §15](ARCHITECTURE.md#semantic-context) |
| Embed worker and knowledge scan | Embedding: `embedding.enabled` (off); file scan runs independently with persistence and a Claude home | embedder at `embedding.url` for embedding, not file scanning | Embeds turns, sessions and knowledge chunks; indexes changed checkout and Claude home sources through durable location and source claims, with periodic reconciliation. Machine sources are eligible across projects sharing the database | UI `/settings/embedding`; MCP `recall_similar_turns`, `search_project_knowledge` | [`PROJECT_KNOWLEDGE.md`](PROJECT_KNOWLEDGE.md) |
| Reranker client | `rerank.enabled` (off) | reranker at `rerank.url` | `RerankService` scores search candidates against the query; `search_project_knowledge` and `recall_similar_turns` rerank their top `rerank.candidates` results and report the outcome in a `rerank` object; each call is recorded in `memory.search_events` | REST `/api/health` and `/api/capabilities` (`rerank`); settings `rerank.*` | [`ARCHITECTURE.md`](ARCHITECTURE.md#rerankservice) |
| Overnight reranker tuner | `rerank.tuning.enabled` (off) | reranker; quiet window (`rerank.nightly.*_hour_utc`) | `rerank_nightly` grades the day's recorded knowledge searches against 200 reranked candidates into `memory.search_grades`, then tunes the `search.ranking.*` settings, keeping a change only when the share of used references in the top 5 improves by 0.01 and no kind drops; each try is recorded in `memory.search_tuning_runs`; the same night pass writes the reranked top 10 candidates per open work thread to `work.thread_card_candidates` (the thread card's Related section) and queues reranked near-duplicate lesson pairs in `memory.lesson_pair_candidates`, which `mike detect-lesson-relations` judges first | settings `search.ranking.*`, `rerank.tuning.enabled` | [`ARCHITECTURE.md`](ARCHITECTURE.md#overnight-reranker-grading-and-ranking-tuner) |
| Eval metrics | always | no | Daily rollups, rates and alarms over judge output | REST `/api/eval/*`; `mike eval …`; MCP `get_eval_rates`, `list_eval_alarms` | [`IMPROVEMENT_LOOP.md`](IMPROVEMENT_LOOP.md) |
| Directive proposals | `directive_proposer` (off) | no | Proposes standing directives from corrections the operator restated across sessions, by SQL over captured data. The same worker calibrates steerer fire thresholds across sessions. Proposals wait on `/memory`; nothing is injected | REST `/api/directive-proposals`; tables `steering.guard_thresholds`, `steering.threshold_pass_runs`; MCP `list_directive_proposals` | [`ARCHITECTURE.md` §15](ARCHITECTURE.md#cross-session-calibration-and-directive-proposals) |
| Change record | `change_record` (off) | no | Watches checkouts for file changes, commits, pushes and checks so `what_changed` answers without git | MCP `what_changed`; REST `/api/changes` | [`CHANGE_RECORD.md`](CHANGE_RECORD.md) |
| Side calls | `side_calls` (off) | yes: the first model of `side_calls.models` that answers, a local one first | Fills an interactive session's roster name, goal and next steps from its recent turns | MCP `get_workspace_roster` | [`ARCHITECTURE.md`](ARCHITECTURE.md) |
| Memory keeper | `memory_keeper` (off) | no | Keeps a card for each open work thread: where it stands, what is next and what blocks it | the thread card in a session's context | user guide [threads](user-guide/threads.md) |
| Seat memory index | `seat_memory_index` (off) | no | Makes fleet seats' briefs, reports and mail findable in project knowledge | MCP `search_project_knowledge` | [`STARTUP_FLOW.md`](STARTUP_FLOW.md#background-workers-and-their-gates) |
| Retention sweep, mailbox reaper, workspace reaper, channel-link sweep, work registry, health refresher, DB cost monitor, resync | `retention_sweep`, `channel_link_sweep`, `db_resync` (on); the rest always | no | Local housekeeping: TTL deletes (365 d default), expired mail, lapsed roster rows, channel links, DB statement budgets, fallback-to-primary resync | REST `/api/sync/status`, `/api/db-cost` | [`LOCAL_DB_FALLBACK.md`](LOCAL_DB_FALLBACK.md) |
| Project lesson review | `judge_lessons` (off) | yes, one call a review to the `judge_lessons.model` provider, counted in `judge_lessons.maintenance_max_per_day` | One worker, `project_review`, on every machine that can run the model. A project with 20 new verdicts, read only from what the sessions' own tool calls settled, gets a review that continues from its last one, at most about once a day: it keeps, watches or rewords lessons and records findings and open questions. Verify: `GET /api/projects/{project}/state` has `review`; `GET /api/state/project-reviews` lists the accepted reviews since the last daily memory review | REST as named; daily through `scripts/memory-review` | [`SCOPED_WORK.md`](SCOPED_WORK.md#project-lesson-review), user guide [memory](user-guide/memory.md) |
| Scheduled jobs | per-job `<job>.enabled` (on) | the scripts may | Runs repo scripts on a schedule (none but `decision_model` runs Python; `learning_promote` and `learning_audit` are `sh` wrappers for `mike learning promote`, `mike learning-audit`): `learning_promote`, `learning_audit`, `lessons_commit`, `usage_audit`, `lesson_relations`, `memory_review` (`scripts/memory-review`, tested by `scripts/test-memory-review`), `decision_model` (`scripts/decision-model` → `mike decisions train`, trains mike's own model on the machine that serves it), `kit_reviews` (off by default; `scripts/kit-reviews`, tested by `scripts/test-kit-reviews`) | REST `/api/scheduled-jobs`, `POST …/{name}/run`; UI `/settings/workers` | [`LEARNING_OPERATIONS.md`](LEARNING_OPERATIONS.md) |

#### Decisions layer

Where the decisions layer lives: the decider, the calls to mike's own model (`ours/`) and the record writer are in `crates/mike-base/src/llm/decisions/`; the settings (one `decisions.<point>.mode` per point, `decisions.claude_plan_share_pct` and `local_answers.corrections`) are in `crates/mike-base/src/settings/meta_decisions.rs`; `crates/mike-lessons/src/decision_labels/` writes the labels (setting `decision_labels.second_judge_per_day`) and collects the evidence of `crates/mike-base/src/llm/decisions/learning/` every hour (tables `decisions.learning_*`), and `crates/mike-lessons/src/local_answers/` runs the local model's answers (`decisions.local_answers`, settings `local_answers.machine`, `local_answers.url`, `local_answers.model`, `local_answers.decides`), which the turn judge asks for itself through `crates/mike-features/src/local_judge/`; `crates/mike-features` holds `steerer/decisions_loop.rs` and the calibration route (`api/decisions_calibration.rs`), which feeds the page's weekly tables; the fleet points are `crates/mike-fleet/src/launch/fleet/decisions/`; the other points sit beside the code they replace, listed in ARCHITECTURE section 18b. The layer has 41 points: 36 in `POINTS` and 5 in `FLEET_POINTS`. The `decisions` toggle is off by default and each point's mode (`off`, `shadow`, `on`) defaults to `on`. The scheduled job `decisions_loop` (setting `decisions_loop.enabled`, `scripts/decisions-loop`, hourly check, one run per 24 hours) and the wright check `decisions_health` (daily) watch it. To check it on a running mike, run `curl -s http://localhost:9989/api/decisions/calibration` and read `layer.on` (false when the toggle is off, as `layer.reason` says) and each point's `score.counts.calls` over the 14-day window (`score` is null for a point that has not run). To count what the layer did in the last day, run `SELECT point, applied, count(*) FROM decisions.records WHERE created_at > now() - interval '1 day' GROUP BY 1, 2 ORDER BY 1, 2;` read-only against the capture database.

The Decisions page (`/decisions`, a page per point and per decision) shows what answers each point, how fast, what proves its answers right, and why a point has not learned. Its routes are the part `decisions_view`: `crates/mike-features/src/decisions_view/` (states, summaries, `part.rs`), handlers in `crates/mike-features/src/api/decisions_points.rs`, SQL in `crates/mike-base/src/llm/decisions/view/`, the list of points in `crates/mike-base/src/llm/decisions/registry.rs`. The page is `frontend/src/routes/decisions/` with `frontend/src/lib/components/decisions/`. How it separates proof, clues and agreement is in [`ARCHITECTURE.md`](ARCHITECTURE.md#the-decisions-page). To check it on a running mike, run `curl -s 'http://localhost:9989/api/decisions/points?days=7' | jq '.states, (.points | length)'`: it gives the number of points in each state, which add up to the 41 points. `curl -s http://localhost:9989/api/decisions/points/text_origin` answers 404 with `"retired": true`. `curl -s http://localhost:9989/api/decisions/model-runs | jq '.runs[0]'` shows the last training of the model.

### Sessions, fleets, mail and threads (coordination)

| Capability | Code | Surfaces | Doc |
|---|---|---|---|
| Start Claude Code through mike with a session id, proxy env or sidecar route, folder trust | `claude.rs`, `claude_code/` | `mike claude`, `mike claude-code status\|mcp\|route\|shell\|mods\|trust` | user guide [command-line](user-guide/command-line.md) |
| Spawn sessions into terminal surfaces (tab, split, panel) with name, role, goal, instructions and a brief; warm templates and fork | `launch/` (backends `herdr`, `herdr_core`, `tmux`, `terminal`, `none`; `ghostty` is a reserved name with no backend yet) | `mike spawn open\|list\|kill\|doctor\|warm\|fork\|templates\|reap`; REST `/api/launches/*`; MCP `spawn_session`, `list_launches`, `kill_session` | [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md), user guide [sessions](user-guide/sessions.md) |
| Fleets: several seats working one goal with tasks, checks, verdicts, a record of the run | `launch/fleet/`, `.claude/fleet/` (rules, roles, leaves) | `mike fleet …`, `mike discover`; REST `/api/fleets/*`; MCP `define_fleet`, `get_fleet`, `fleet_commit`, `fleet_check`, `fleet_report`, `fleet_verdict`, `fleet_decide`, `fleet_propose`, `fleet_split`; UI `/fleet`; mod `fleet-comms`; toggle `fleet_auto_start` (on) | [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md), [`fleets/events.md`](fleets/events.md), [`fleets/isolated-checks.md`](fleets/isolated-checks.md), user guide [fleets](user-guide/fleets/README.md) |
| Managed Codex fleet seats: app-server start, resume and turn control | `crates/mike-codex/` (independent client), `launch/codex/` (host integration), `mail_outbox/codex.rs` (mail delivery) | Fleet `runtime: codex`; real-runtime checks remain opt-in host tests | [`CODEX_DEVELOPMENT.md`](CODEX_DEVELOPMENT.md) |
| Ordinary Codex terminals with proxy capture and shared launch identity | `mike-codex/interactive.rs` and `setup.rs` (provider), `mike-launch/launch/codex/interactive.rs` (host), `mike-runtime/runtime/codex_proxy_identity.rs` (binding), `mike-features/proxy/responses_capture/` (capture) | `mike spawn open <folder> --runtime codex`; MCP `spawn_session(runtime: "codex")`; fresh sessions on the selected Herdr, Herdr-core, tmux or terminal backend | [Codex guide](user-guide/codex.md), [`CODEX_DEVELOPMENT.md`](CODEX_DEVELOPMENT.md) |
| Codex prompts as operator turns, for the judges, classifiers and steerers | `mike-codex/exchange/` (what an exchange adds), `mike-features/proxy/responses_capture/turns.rs` (the row) | `memory.operator_turns` and `decisions.records` of a session whose `runtime.session_facts.runtime` is `codex` | [`CODEX_CAPTURE.md`](CODEX_CAPTURE.md#from-exchange-to-turn) |
| Codex proxy mail/reminders and native idle notice | `mike-codex/injection.rs` and `queue.rs` (provider), `mike-features/proxy/responses_capture/` (host), `mike-launch/mail_outbox/codex_queue.rs`, `mailbox.capture_deliveries` (receipt) | Focused provider, capture/mail receipt and recovery tests; native queue probe on Codex 0.171/0.172 | [`CODEX_DEVELOPMENT.md`](CODEX_DEVELOPMENT.md), [`INJECTION_TRUST`](INJECTION_TRUST.md) |
| Codex MCP caller and mail sender identity | `mike-mcp/src/caller/codex.rs`, `mike-runtime/src/api/codex_session.rs` | MCP request metadata resolves through `GET /api/codex/session`; native children retain their own sender | [`MCP_BRIDGE.md`](MCP_BRIDGE.md#codex-caller-identity) |
| Workspace roster: which sessions are live in a project, heartbeats, channel claims | `workspace/`, `workspace_reaper.rs` | REST `/api/workspace/*`; MCP `get_workspace_roster`, `get_fleet_graph`; toggle `workspace_capture_registration` (on) | [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md) |
| Mail between sessions, threads, questions and answers; delivery as a reminder, as native peer mail, or over a Claude Code channel | `store/persistence/mailbox/`, `mcp_channel.rs`, `mailbox_reaper.rs` | MCP `send_session_message`, `get_session_messages`, `ask`, `answer`, `decline`, `read_thread`; REST `/api/sessions/{id}/message*`, `/api/threads/*`; UI `/comms`, `/sessions/<id>/comms`; toggles `native_peer_mail`, `mailbox_redelivery` (off); mod `mike-mail` | [`INJECTION_TRUST.md`](INJECTION_TRUST.md), user guide [reading-sessions](user-guide/reading-sessions.md) |
| Work threads: work that outlives a session, with checkpoints and dependencies | `work_threads/` | `mike thread import`; REST `/api/work-threads/*`; MCP `work_thread_list\|get\|checkpoint\|add_entry`; mod `thread` | user guide [threads](user-guide/threads.md) |
| Knowledge kinds defined as data (a table and its columns become a searchable kind; no code) | `api/project_knowledge/kinds.rs`, `memory.define_knowledge_kind` | REST `GET`/`POST /api/knowledge/kinds`, `GET /api/knowledge/kinds/tables`, `POST /api/knowledge/kinds/preview`, `PATCH`/`DELETE /api/knowledge/kinds/{kind}`; UI `/settings/knowledge` | [`PROJECT_KNOWLEDGE.md`](PROJECT_KNOWLEDGE.md#knowledge-kinds) |
| Project knowledge: projects, locations, knowledge sources (memory files, skills), hybrid search | `knowledge_scan/`, `api/handlers/knowledge*`, `scripts/knowledge/` | REST `/api/knowledge/*`, `/api/projects/*`; MCP `define_project`, `register_project_location`, `search_project_knowledge`, `read_project_knowledge`; UI `/projects/<path>` | [`PROJECT_KNOWLEDGE.md`](PROJECT_KNOWLEDGE.md), user guide [projects](user-guide/projects.md) |
| Projects: which project and location each session is in, placed once from its working directory and re-placed when a deeper location appears; a folder that holds several repositories is a project for the sessions started in it (#884); every page names a project through `projectNames` (`frontend/src/lib/projectNames.svelte.ts`), from the names, folder and machine in `GET /api/projects` (#896); filter rules, fleets, runs and recall topics keyed by project id | `mike-base` `store/persistence/project_state/` (placement, selector, `LocationIndex`, session project map, refreshers), `project_merge.rs`, migrations `20261209110000`–`20261209110012` | `mike project show <uuid\|path\|name>` (each location's default branch and instruction files, and the project's check commands), `mike project checks <project> [--test CMD] [--build CMD] [--lint CMD] [--clear KIND]`, `mike project show --unresolved [--machine <name\|uuid\|all>] [--since] [--until]`, `mike resolve-session-projects [--rule replace] [--execute]`; REST `GET /api/projects/locate?path=&machine=`; `scripts/project-breakdown <machine\|all> <since> <until>` | [`ARCHITECTURE.md`](ARCHITECTURE.md), [`SCHEMA.md`](SCHEMA.md#domain-projects) |
| Session tree: every session belongs to a machine, and a located session to a location whose project and machine it shares; sessions are created only by `admit` and placed after the registration commits; `serve` does not bind without a joined machine (temet-ai/mike#630) | `mike-base` `store/persistence/session_tree/` (`admit.rs`, `place.rs`), `project_state/session_map.rs` (`SessionPlaceMap`), `crates/mike/src/serve/machine_join.rs`, migrations `20261212100000`–`20261212100011` and `20261220100000` (#665 drops the fill trigger) | View `sessions.session_places`; constraints `sessions_machine_fkey`, `sessions_location_project_fkey`, `sessions_location_machine_fkey`, `sessions_located_has_machine`. Verify: `scripts/cx nextest run -p mike --test tree_guard` (no session INSERT outside `admit.rs`, no write of a session's machine, location or project outside their owners, no hostname read outside `machine_identity` and `machine_state`, no `projects.machines` lookup by name outside `machine_state`, whose `named` holds the one name matcher) and `scripts/cx nextest run -p mike-base --profile db session_tree` (the view and admit DB tests) | [`ARCHITECTURE.md`](ARCHITECTURE.md), [`SCHEMA.md`](SCHEMA.md#sessionssessions) |
| Session state: what kind of session each one is (a TemeT or temet-work stage folder makes it `stage`, rule `stage_cwd`, #604), who started it and what for (the `x-session-origin` header, else its launch, Wright run, folder, first prompt or entrypoint, #695), its client, version and model, whether it is active, open, idle or ended and why it ended, and the contexts its compactions start; lessons and recall topics count as held per context (temet-ai/mike#626) | `mike-base` `session_state/` (kind rules, `origin` rules and header, lifecycle, contexts `assign`, the `current` cache, the hourly `session_lifecycle_sweep`), `store/persistence/session_state/` (first sight, end writers, context writers, sweep statements), `mike-features` `pipeline/held.rs` (`BindOutcome`), `mike-lessons` `recall_injector/client_topics.rs`, migrations `20261213100001`–`20261213100011`, `20261214162601`–`20261214162606`, `20261231211300`–`20261231211304` and the drops `20261224100000`–`20261224100002` | Columns `kind`, `kind_rule`, `launcher`, `launcher_rule`, `launched_for`, `ended_at`, `ended_reason` and the other facts on `sessions.sessions`; view `sessions.session_lifecycle`; tables `state.session_contexts`, `state.session_context_reports`; function `state.current_context`; worker `session_lifecycle_sweep` (role `session_lifecycle`). Verify, read-only as `mike_adhoc`: `select l.lifecycle, l.ended_reason, count(*) from sessions.session_lifecycle l group by 1, 2 order by 3 desc`, `select kind, kind_rule, count(*) from sessions.sessions group by 1, 2 order by 3 desc` (after the sweep's first passes no row has a NULL kind), `select launcher, launcher_rule, count(*) from sessions.sessions where first_seen > now() - interval '7 days' and client = 'claude_code' group by 1, 2 order by 3 desc` (no NULL launcher), `select count(*) from sessions.session_lifecycle where lifecycle <> 'ended' and last_active_at < now() - interval '25 hours'` (0 once the sweep has run), and `select cause, count(*) from state.session_contexts group by 1`. Tests: `scripts/cx nextest run -p mike-base --profile db session_state` | [`ARCHITECTURE.md` §18c](ARCHITECTURE.md#18c-session-state), [`SCHEMA.md`](SCHEMA.md#sessionssession_lifecycle-view), [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md#how-a-session-ends) |
| Interjections: what a person typed into the sessions TemeT, temet-work, a fleet or another program started, kept whole and labelled by kind (`progress`, `push_to_finish`, `stage_correction`, `frustration`, `instruction`, `clarification`); the ask-kit mike kit is meant to read them for those programs and does not yet; no steerer runs on such a turn, and a `stage_correction` becomes a proposed lesson for that stage's sessions only (#697) | `mike-base` `session_state/interjection.rs`, `mike-features` `steerer/fleet/interjection.rs`, `steerer/correction_classifier/`, `store/persistence/interjections.rs`, `mike-lessons` `store/persistence/lessons/proposals/interjections.rs`, `mike` `api/interjections.rs` | Table `memory.interjections`; REST `GET /api/interjections?since&until&launcher&issue&stage&role&kind&limit&offset`, `GET /api/interjections/weekly?since&until&launcher`; CLI `mike interjections-backfill --from <ts> [--execute]`. Rows are recorded while `steerer` is on and labelled while `decisions` is on. A row left without a kind is asked about again once an hour (`dossier/ask_again.rs`, role `dossier_ask_again`, #1050). Verify: `curl -s 'localhost:9989/api/interjections/weekly?since=2026-12-01'`. Tests: `scripts/cx nextest run -p mike-features --profile db interjection` | [`ARCHITECTURE.md`](ARCHITECTURE.md), [`SCHEMA.md`](SCHEMA.md#memoryinterjections) |
| Each state shown in one place: what mike knows about a session, a project, a machine and mike itself right now, and the milestone's measures, read from the loaders the parts act on; every request's manifest and every model call names the state it read (temet-ai/mike#633) | `mike` `api/state_routes/` (`session.rs`, `project.rs`, `machines.rs`, `mike.rs`, `measures.rs`), `api/manifest/state.rs`, `mike-features` `proxy/engine/state_stamp.rs`, `mike-base` `wire/manifest.rs`, `store/persistence/state/milestone_measures.rs`, `store/persistence/state/actor_work.rs`, `mike_state/work.rs`, migrations `20261217100000`–`20261217100003`, `20261217100031`, `20261231210500`–`20261231210504`, `20261231211200` | REST `GET /api/sessions/{id}/state`, `/api/projects/{selector}/state`, `/api/machines`, `/api/machines/{name}`, `/api/mike/state`, `/api/state/measures?from=&to=` or `?deploy=` (all MCP-`Exempt`; the SPA reads all but `/api/machines/{name}` and `/api/state/measures`; the ask-kit mike kit is meant to read them and does not yet); SQL `state.milestone_measures`, `state.actor_work`, `state.actor_progress`, `state.session_work_standing`, `projects.unresolved_breakdown`; the Settings row "Work per session"; `llm.calls.boot_id`, `settings_version`; manifest `state` stamp; Wright checks `lease_without_live_holder`, `setting_machine_cannot_run`, `judged_after_end`, `calls_without_session`, `scoped_work_stuck`. Verify: `curl -s localhost:9989/api/mike/state \| jq '.roles_known, .work'`, `curl -s localhost:9989/api/machines \| jq '.[].name'`, `curl -s localhost:9989/api/mike/state \| jq '.status, .alerts'`, `curl -s 'localhost:9989/api/state/measures' \| jq '.measures'`. Tests: `scripts/cx nextest run -p mike --profile db state_routes` | [`ARCHITECTURE.md`](ARCHITECTURE.md#reading-the-states-633), [`SCHEMA.md`](SCHEMA.md#llmcalls) |
| Wright: checks mike itself every five minutes, and within a minute of a failed request or a changed machine, model link, dependency, role or setting, for the machine or role that changed where the check allows it; finds the cause of a problem in investigations that continue from the last accepted finding; applies known fixes, repairs and follow-ups; answers the operator (temet-ai/mike#781); off by default; [`WRIGHT_DRILL.md`](WRIGHT_DRILL.md) runs it in an isolated copy | `mike` `wright/` (`watch/`, `investigate/`, `remedies/`, `repair/`, `followups/`, `conversation/`), `mike-base` `mike_state/signals.rs`, migration `20261231211000` | REST `/api/wright/*`; MCP `wright_checks`; UI `/wright`; toggle `wright` | [`ARCHITECTURE.md`](ARCHITECTURE.md), [`SCOPED_WORK.md`](SCOPED_WORK.md#machine-recovery-and-wrights-causes), figures [`wright-causes.sql`](measurements/wright-causes.sql) |
| Skills: drafts from accepted lessons, policy, install and retire, live outcomes | `lesson_proposer/`, `lesson_promotion/` (`mike learning promote`; standing lessons to `.claude/rules/mike-lessons.md` in the checkout and its linked worktrees, routes in `memory.lesson_routes`) | REST `/api/skills/*`; CLI `mike learning promote`; UI `/skills` | [`LEARNING_OPERATIONS.md`](LEARNING_OPERATIONS.md) |
| Claude Code mods: sessions pane, mail on the status line, `/recall`, fleet pane, `/mods`, thread skills | `mods/` | `mike claude-code mods` | [`mods/README.md`](../mods/README.md), user guide [mods](user-guide/mods.md) |

### Setup, operation and repair

| Capability | Code | Surfaces | Doc |
|---|---|---|---|
| Guided setup: welcome, machine, database, service, claude, features, models, embeddings, terminal, ready | `setup/`, `tui/screens/setup/` | `mike setup [step]`, `--mode trial\|docker\|existing`; UI `/settings/setup` | user guide [setup](user-guide/setup.md) |
| Feature presets | `feature_presets/` | `mike features watch-only\|recommended\|everything` | [`FEATURES.md`](FEATURES.md#three-starting-points-mike-features) |
| Database: provision an owned Docker PostgreSQL 19, check an existing one, native install | `setup/cli.rs`, `db_provision/` | `mike database provision\|check\|stop`, `mike db up\|down\|status\|check\|native` | [`INSTALLED_DATABASE.md`](INSTALLED_DATABASE.md) |
| Local fallback database with resync to the primary | `config/persist_bootstrap.rs`, `resync/` | boot keys `local_database_url`, `db_fallback_enabled` | [`LOCAL_DB_FALLBACK.md`](LOCAL_DB_FALLBACK.md) |
| Health checks, support bundle | `doctor/` | `mike doctor [--json] [--support-bundle]` | user guide [troubleshooting](user-guide/troubleshooting.md), [`PILOT_FEEDBACK.md`](PILOT_FEEDBACK.md) |
| Background service | `service/` | `mike service install\|status\|restart\|uninstall` | user guide [command-line](user-guide/command-line.md) |
| MCP registration in Claude Code | `setup/mcp/` | `mike mcp probe\|register\|unregister`, `mike claude-code mcp` | user guide [mcp](user-guide/mcp.md) |
| Config: file, env, CLI layers; live settings overlay with history | `config/`, `settings/`, `user_config/` | `mike print-config [--shell\|--paths\|--machine <name\|uuid>]`, `mike config path\|import-env`, `mike import-dotenv`; REST `/api/settings*`, `/api/config/change-log`; UI `/settings/*`, `/settings/history` | [`CONFIGURATION.md`](CONFIGURATION.md), user guide [settings](user-guide/settings.md) |
| State that survives restarts: one handle (`StateStore`, `SessionMemos`) over the `state` schema, one `StateWriter` per process, the boot load and one `state.boots` row per boot (temet-ai/mike#632) | `crates/mike-base/src/state_store/`, `store/persistence/state/`, `crates/mike/src/serve/state_boot.rs` | `/api/health` `unrecorded_state_writes` (writes given up) and `state_read_timeouts` (primes that did not answer); `state.boots.unsaved_at_stop`; check `scripts/cx nextest run -p mike --test state_store_inventory` (every static and listed field store has one kind in `crates/mike/tests/state_stores.toml`, and no handle, cache or in-flight store clears itself whole) | [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-state-survives-restarts), [`SCHEMA.md`](SCHEMA.md#domain-state) |
| Machine state: each machine's name, build, heartbeat, sidecar and what it can run; worker roles go only to a machine that can run them, a down holder's roles are taken over, a shared model setting no up machine can run is refused (temet-ai/mike#628); a machine whose Claude account is refused gets no Claude work until a check is answered (temet-ai/mike#1179) | `crates/mike-base/src/machine_state/`, `crates/mike-base/src/worker_roles.rs`, `store/persistence/worker_leases/gate.rs`, `crates/mike-features/src/machine_probe/`, `llm/claude/account.rs`, `settings/capability_check.rs`, `crates/mike/src/serve/machine_join.rs` | `mike machine list\|show\|name\|wait`; views `state.machine_now`, `state.machine_beat`; deploys wait through `scripts/lib/machine-wait.sh`. Verify: `mike machine list` shows every machine up with the deployed build and its capabilities; check `scripts/cx nextest run -p mike-base machine_state` | [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-machine-state-decides-where-work-runs), [`SCHEMA.md`](SCHEMA.md#projectsmachines) |
| Mike state: each running mike's loaded settings version and pending restart keys, config listener and change feed, worker records and role status, database and OpenRouter credit conditions; sessions keep their first-request toggles across a restart (temet-ai/mike#629) | `crates/mike-base/src/mike_state/`, `crates/mike-base/src/worker_state/`, `crates/mike-features/src/state/toggle_freeze.rs`, `crates/mike/src/serve/state_live.rs`, `crates/mike-setup/src/doctor/state.rs` | views `state.mike_now`, `state.worker_roles`, `state.settings_in_force`; `/api/health` `state`; `mike doctor`; `mike print-config [--machine <name\|uuid>]`; `mike migrate-check` (machine builds against the ledger); `GET /api/sessions/{id}/delivery` (frozen version). Verify: `mike doctor` shows the `Mike state` line ok, and `SELECT name, settings_version, generation_now, listener, feed, role_counts FROM state.mike_now` read-only shows every machine current and connected | [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-mike-state-records-what-each-running-mike-has-loaded-runs-and-depends-on), [`SCHEMA.md`](SCHEMA.md#domain-state) |
| Migrations: applied only by `mike serve`; other commands refuse on a mismatch | `store/persistence/migrations/` | `mike migrate-check`, `mike forget-retracted-migrations` | [`DEVELOPMENT.md`](DEVELOPMENT.md) |
| Backfills and repairs for older captures; space reclaim | `config/subcommands/` | `mike backfill-*`, `interjections-backfill`, `reclassify-system-prompts`, `repair-session-prompts`, `restamp-sidecar-origins`, `demote-duplicate-first-turns`, `compact-request-bodies`, `reclaim-space`, `sweep-orphaned-messages` | user guide [command-line](user-guide/command-line.md#repair-and-analysis-commands) |
| Research and tuning: eval runs and gates, semantic backtests, directives | `config/subcommands/{semantic,directives}.rs`, `eval/` | `mike eval …`, `mike semantic …`, `mike directives …`, `mike export-analysis-corpus` | [`IMPROVEMENT_LOOP.md`](IMPROVEMENT_LOOP.md), [`SECURITY.md`](SECURITY.md) |
| Backup, restore, upgrade check, uninstall | `uninstall/`, `scripts/release/recovery.py` | `mike uninstall [--purge]`, `scripts/release-maintenance` | [`RECOVERY.md`](RECOVERY.md), user guide [backup-and-recovery](user-guide/backup-and-recovery.md) |

## Feature toggles at a glance

Defined in `crates/mike-base/src/feature_toggles/mod.rs`; changed with
`PATCH /api/settings/features/{key}` or on `/settings`. A stored value always
wins over a code default, so an upgrade never changes what an install does.

- **On by default (local only):** `lesson_worker`, `harvester`, `db_resync`,
  `retention_sweep`, `channel_link_sweep`, `workspace_capture_registration`,
  `fleet_auto_start`, `prompt_assistant` (read only by the SPA),
  `semantic_context` (refuses a non-loopback embedder),
  `mod_lesson_delivery` and the ten `client_serves_*` keys (they let tether take a stage over),
  `launch_brief` (mails a long launch brief from mike).
- **Off by default, rewrite traffic:** `reminders`, `recall_injector`,
  `agent_lessons`, `self_identity_reminder`, `workspace_briefing`,
  `mailbox_redelivery`, `repeated_notices`, `reminder_on_token`,
  `change_record_tail`, `weasel_intercept`, and the
  settings `reminders.inject_lessons`, `compression_dedup.enabled`.
- **Off by default, call a model:** `steerer`, `judge_worker`,
  `session_judge`, `judge_lessons`.
- **Off by default, local:** `dossier_builder`, `directive_proposer`,
  `change_record`, `native_peer_mail`.

Presets (`feature_presets/plan.rs`): **watch-only** is every default;
**recommended** adds `recall_injector`, `agent_lessons`, `reminders`,
`reminders.inject_lessons` and, after alpha.5, `code_findings` with its
`change_record` and `code_scan` prerequisites; **everything** turns every feature toggle on. Presets do not
reset filter rules or separate settings such as `embedding.enabled` and `rerank.enabled`.

## The `mike` command tree

Root: `crates/mike/src/cli.rs`; the maintenance commands are flattened from
`config/subcommands/mod.rs`. Full flags: `mike <cmd> --help`; the user guide's
[command line](user-guide/command-line.md) page documents each and is tested
against the binary.

```
mike                       TUI on a terminal, `serve` otherwise
mike serve | doctor | setup [step] | features <preset> | uninstall [--purge]
mike claude [args]         start Claude Code through mike
mike claude-code status|mcp|route|shell|mods|trust
mike mcp probe|register|unregister
mike database provision|check|stop        mike db up|down|status|check|native
mike service install|status|restart|uninstall
mike forward [serve|export-ca|ca-path|print-config]
mike spawn open|list|kill|doctor|warm|fork|templates|reap
mike fleet status|list|start|stop|summary|focus|commit|check|where|gate|record
mike discover | thread import | project move|show | resolve-session-projects
mike config path|import-env    mike import-dotenv | print-config | migrate-check
mike backfill-* | reclassify-system-prompts | repair-session-prompts
mike restamp-sidecar-origins | demote-duplicate-first-turns | origin-backfill
mike interjections-backfill --from <ts> [--execute]
mike second-answers --count <n> [--point <point>] [--from <ts>] [--execute]
mike finish-check-lessons [--limit <n>] [--texts] [--json] [--sessions <file>]
mike compact-request-bodies | reclaim-space | sweep-orphaned-messages
mike forget-retracted-migrations | detect-lesson-relations
mike eval … | semantic … | directives …
mike dossier-backfill | dossier-parity | dossier-render
mike export-analysis-corpus --out
```

`mike-mcp [serve|list-tools] [--<profile>]`; `proxy-forward serve|export-ca|print-config`.

## MCP companion

`crates/mike-mcp/` exposes 127 tools (`tools/catalogue.rs`) over stdio, each
with a `select` projection, plus the resources `proxy://status`,
`proxy://requests`, `proxy://sessions`, `proxy://requests/{id}`,
`proxy://sessions/{id}`. Profiles (`profiles.rs`): `core` (the default: what
you reach for while investigating a session), `full`, and the seat profiles
`worker`, `coordinator`, `acceptance`, `observer`, `retrospective`,
`reference`, `problem_solver`. Set with `MIKE_MCP_PROFILE` or `--<profile>`;
`MIKE_INSPECT_URL` points it at the inspect bind. Tools are added only when a
workflow needs one; `crates/mike-mcp/tests/manifest_coverage.rs` rejects a tool
without a route and `crates/mike/src/api/manifest/*.rs` marks every route
`Exempt` or covered. [`MCP_BRIDGE.md`](MCP_BRIDGE.md) has the families and the
seat contracts; `mike-mcp list-tools --full --json` is the catalogue.

## Inspect API

`crates/mike/src/api/manifest/` holds one file per area; each row names the
route, the handler and its MCP coverage. Areas: `requests`, `sessions`,
`session_mail`, `memory`, `lesson_delivery`, `projects`, `knowledge`,
`filters`, `prompts`, `steering`,
`evaluations`, `verdicts`, `dossier`, `eval`,
`eval_metrics`, `semantic`, `cross_session`, `improvement`, `skills`,
`skill_outcomes`, `proposals`, `fleets`, `launches`, `workspace`, `questions`,
`work_threads`, `changes`, `config_history`, `state`, `anthropic`, `setup`,
`websocket`. The inspect router has a 30 s timeout; a host guard refuses
non-loopback `Host` headers unless `inspect_allowed_hosts` names them
(`web_base/host_guard.rs`).

## Web UI

SvelteKit, file routing under `frontend/src/routes/`, SSR off. The left menu
groups pages as Overview, Levers, Insight and System; the user guide's
[Find a page](user-guide/pages.md) maps every route to its guide page.

- **Overview:** `/`, `/projects[/<path>[/graph]]`, `/sessions`,
  `/sessions/<id>[/graph|/comms|/requests/<id>]`, `/comms`,
  `/sessions/improvement[/lessons/<id>]`,
  `/sessions/labelling[/accuracy[/<run>[/review]]]`.
- **Levers:** `/filter/workbench`, `/steering[/<id>]`.
- **Insight:** `/analysis`, `/prompts[/main|/new|/subagent/<persona>|/volatile-lines]`,
  `/agents[/<id>]`, `/fleet`, `/tools`, `/decisions[/<point>[/<id>]]`,
  `/diagnostics/agent-dispatches`.
- **System:** `/machines` (every machine: build, heartbeat, roles, capabilities; temet-ai/mike#633), `/memory`, `/skills[/<id>]`, `/proposals`, `/diagnostics/memory`,
  `/settings[/steering|/workers|/assistants|/embedding|/flagging|/integrations|/history|/setup]`,
  `/help[/guides|/glossary|/docs/<slug>]`.
- Redirects: `/steerers` → `/steering?tab=fleet`, `/judges/*` and
  `/judge-disagreements/*` → `/sessions/labelling/*`.

Frontend conventions, component catalogue and route contracts:
[`docs/frontend/CONVENTIONS.md`](frontend/CONVENTIONS.md),
[`docs/frontend/COMPONENT_CATALOGUE.md`](frontend/COMPONENT_CATALOGUE.md),
[`docs/frontend/ROUTES.md`](frontend/ROUTES.md); Storybook's Foundations stories are
the visual source of truth.

## Terminal UI

`crates/mike-setup/src/tui/`: Home (services and status; `s` setup, `l` start or
stop, `t` launch Claude, `r` refresh), Config (toggles and settings), Setup
(the wizard steps listed above), Start/Stop, Sessions, Requests and Request
detail. [`tui/STYLE_GUIDE.md`](tui/STYLE_GUIDE.md) and
[`tui/LAYOUT.md`](tui/LAYOUT.md) define it; user guide
[terminal](user-guide/terminal.md) describes using it.

## Storage

- **In-memory ring buffer** always runs and backs the live views
  (`store/mod.rs`, `store/retention.rs`; `max_requests`, `max_store_bytes`,
  `max_age`, memory-pressure eviction).
- **PostgreSQL 19 + pgvector** is the primary (`database_url`), with three pool
  classes (capture, interactive, background). Schemas: `requests`, `responses`,
  `sessions`, `system_prompts`, `prompt_kinds`, `tools`, `memory`, `steering`,
  `session_judges`, `eval`, `llm`, `mailbox`, `messages`, `workspace`, `work`,
  `launch`, `agents`, `remote_control`, `projects`, `rules`, `overrides`,
  `config`, `jobs`, `sync`, `runtime`, `state`. [`SCHEMA.md`](SCHEMA.md) has a section per
  table; the migrations folder is authoritative.
- **Local fallback** (`local_database_url`) with resync; **trial** mode keeps
  everything in memory.
- Retention: sessions older than `default_ttl` (365 days) are swept; pinned
  projects and sessions are kept.

## Configuration

Boot config: defaults < `~/.config/mike/config.toml` < `MIKE_*` env < CLI
flags (`config/load/mod.rs`). Env names are the key upper-cased with `__` for
nesting (`MIKE_EMBEDDING__ENABLED`); `MIKE_LISTEN_ADDR` and
`MIKE_INSPECT_ADDR` are the bind aliases. Runtime settings are a separate
database-backed overlay (`settings/`), changed with `PATCH /api/settings/{key}`
and shown by `mike print-config` under `LIVE OVERLAY`. Every key:
[`CONFIGURATION.md`](CONFIGURATION.md).

## What leaves the machine

Nothing but the forwarded request to `upstream_url`, until an operator turns on
a model-calling feature (OpenRouter or a configured provider), points
an enabled `embedding.url` or `rerank.url` service off loopback, changes the semantic
embedder, sets `otel_endpoint`, or runs a model-backed command such as
`detect-lesson-relations`. MCP search results and injected
lessons also become context in subsequent requests to Anthropic. Model jobs routed to
`claude/` or `codex/` use those tools' sign-ins; local CLI execution does not mean local
model inference (`crates/mike-base/src/llm/model_ref.rs`). The ledger that
changes with the code is
[`WHAT_MIKE_STORES_AND_SENDS.md`](WHAT_MIKE_STORES_AND_SENDS.md); the user
narrative is [privacy](user-guide/privacy.md); the trust boundary is
[`SECURITY.md`](SECURITY.md).

## Known gaps and vestigial code

Facts a reader would otherwise rediscover the hard way.

- Managed Codex fleet launch and mail are connected through `launch/codex/`
  and `mail_outbox/codex.rs`. The app-server client is in `crates/mike-codex/`;
  protocol, hook, telemetry and Responses decoding are tested there independently.
  Mike owns bounded common observation storage, mail policy and the shared roster,
  fleet-seat and session readers. Ordinary hook-boundary mail is distinct from
  managed control; queue success does not imply message consumption.
  The Codex CLI as an LLM provider (`llm/codex`) is a separate integration.
- `composition_enabled` is read by the banner and `print-config` only; the
  composition stage does not consult it.
- `prompt_assistant` is a toggle only the SPA reads.
- `confirm_message_receipt`, `register_workspace_session` and
  `workspace_heartbeat` are in `CORE_TOOL_NAMES` but `FULL_ONLY_TOOLS` removes
  them, so they are full-only.
- The agent names in `AGENTS.md`'s routing table (`rust-developer`,
  `frontend-developer`, …) are user-level agents, not files in this repository;
  `.claude/agents/` holds only the two fleet agents.

## Documentation index

Start with the [user guide](user-guide/README.md) for anything a user does;
it is published to the site, checked by `scripts/check-user-guide`, and its
command and settings pages are tested against the binary.

**Design and flows (contributor)**

| Doc | Read it for |
|---|---|
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Rationale, decisions, module map, the operator-turn lifecycle |
| [`SCOPED_WORK.md`](SCOPED_WORK.md) | Subject ownership and actor continuity; the session roster queue, shared admission and remaining migrations |
| [`../ARCHITECTURE.md`](../ARCHITECTURE.md) (root) | Developer quick start: conventions, test tiers, how to add code |
| [`REQUEST_FLOW.md`](REQUEST_FLOW.md) · [`STARTUP_FLOW.md`](STARTUP_FLOW.md) | One request through both binds; `mike serve` from boot to shutdown |
| [`animations/README.md`](animations/README.md) | Animated diagrams of a turn, the pipeline, the earlier two-phase write (not redrawn since mike#752) and boot |
| [`SCHEMA.md`](SCHEMA.md) · [`RUNTIME_CONTRACT.md`](RUNTIME_CONTRACT.md) | Tables; the runtime identity and event contract |
| [`CAPTURE_OUTAGES.md`](CAPTURE_OUTAGES.md) · [`CAPTURE_RETAINED_BYTES.md`](CAPTURE_RETAINED_BYTES.md) | What happens when capture stalls; the byte budget of a live stream |
| [`FORWARD_PROXY_WEBSOCKET_UPGRADE.md`](FORWARD_PROXY_WEBSOCKET_UPGRADE.md) | The sidecar's MITM, upgrade and failover |
| [`OPERATOR_TURN_ATTRIBUTION.md`](OPERATOR_TURN_ATTRIBUTION.md) | Which turns count as the operator's own lane |

**Features and behaviour**

| Doc | Read it for |
|---|---|
| [`FEATURES.md`](FEATURES.md) | Every switch: default, what it rewrites, what it sends |
| [`CONFIGURATION.md`](CONFIGURATION.md) | Every boot key and `MIKE_*` variable |
| [`SECURITY.md`](SECURITY.md) · [`LOCAL_ACCESS.md`](LOCAL_ACCESS.md) · [`WHAT_MIKE_STORES_AND_SENDS.md`](WHAT_MIKE_STORES_AND_SENDS.md) | Trust boundary, listener policy, the stores-and-sends ledger |
| [`INJECTION_TRUST.md`](INJECTION_TRUST.md) | Which injected text a session may act on; read before designing an injection |
| [`STEERING_EXTENSION.md`](STEERING_EXTENSION.md) | Adding a steerer, a turn-end check or judge context |
| [`IMPROVEMENT_LOOP.md`](IMPROVEMENT_LOOP.md) · [`LEARNING_OPERATIONS.md`](LEARNING_OPERATIONS.md) | Judge → lessons → skills, and the jobs that run it |
| [`PROJECT_KNOWLEDGE.md`](PROJECT_KNOWLEDGE.md) | Projects, locations, knowledge sources and search |
| [`CHANGE_RECORD.md`](CHANGE_RECORD.md) | The per-checkout record behind `what_changed` |
| [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md) · [`fleets/events.md`](fleets/events.md) · [`fleets/isolated-checks.md`](fleets/isolated-checks.md) | Spawning, fleets, their event log and isolated checks |
| [`MCP_BRIDGE.md`](MCP_BRIDGE.md) | Tool families, profiles, seat contracts |
| [`decisions/`](decisions/) · [`adr/`](adr/) | Inspection fidelity, prompt shaping on the wire, comment conventions; one superseded ADR |

**Working from a checkout**

| Doc | Read it for |
|---|---|
| [`../AGENTS.md`](../AGENTS.md) | Project instructions: commands, limits, routing work |
| [`GETTING_STARTED.md`](GETTING_STARTED.md) · [`DEVELOPMENT.md`](DEVELOPMENT.md) · [`SETUP.md`](SETUP.md) | The dev stack, the test harnesses, optional dependencies and the `cc` shell function |
| [`INSTALLED_DATABASE.md`](INSTALLED_DATABASE.md) · [`LOCAL_DB_FALLBACK.md`](LOCAL_DB_FALLBACK.md) · [`OFFLINE_DEV.md`](OFFLINE_DEV.md) · [`development/`](development/) | Databases, the fallback, working offline, PostgreSQL 19 and `sqlx` |
| [`TROUBLESHOOTING.md`](TROUBLESHOOTING.md) | Checkout and stack problems (user problems: the user guide) |
| [`SESSION_CONTAINERS.md`](SESSION_CONTAINERS.md) · [`GITHUB_WORKFLOWS.md`](GITHUB_WORKFLOWS.md) | Containerised dev sessions; what CI runs |
| [`frontend/`](frontend/) · [`tui/`](tui/) | Frontend conventions, components, routes, style guide; terminal UI style and layout |

**Releasing**

| Doc | Read it for |
|---|---|
| [`RELEASING.md`](RELEASING.md) | The hub: the alpha route, what is prepared, cargo-dist and Homebrew |
| [`RELEASE_SOURCE_GATES.md`](RELEASE_SOURCE_GATES.md) · [`RELEASE_CONTENT_REVIEW.md`](RELEASE_CONTENT_REVIEW.md) | Source gates; secrets, notices and private words |
| [`RELEASE_ACCEPTANCE.md`](RELEASE_ACCEPTANCE.md) · [`RELEASE_ACCEPTANCE_MATRIX.md`](RELEASE_ACCEPTANCE_MATRIX.md) · [`RELIABILITY_RUNNER_IMAGE.md`](RELIABILITY_RUNNER_IMAGE.md) | The acceptance journeys, the matrix (pinned by `scripts/release/`), the reliability runner |
| [`RELEASE_PUBLICATION.md`](RELEASE_PUBLICATION.md) · [`RECOVERY.md`](RECOVERY.md) · [`PILOT_FEEDBACK.md`](PILOT_FEEDBACK.md) | Publication tooling; backup, restore and upgrade; the alpha feedback kit |
