---
title: Startup flow — mike + mike-mcp
status: active
created: 2026-05-22
updated: 2026-12-23
summary: Symbol-cited startup sequence for the mike and mike-mcp binaries — CLI dispatch, the pre-bind reconciliations, every background worker and its gates, the three listeners, and shutdown.
---

# Startup flow — mike + mike-mcp

> Last verified 2026-11-06 against `crates/mike/src/main.rs`, `crates/mike/src/cli.rs`, `crates/mike/src/serve/`, and `crates/mike-mcp/src/main.rs`. Citations name a function, type or constant rather than a line number — grep the named symbol. Pair this doc with [`REQUEST_FLOW.md`](REQUEST_FLOW.md) for what happens once the binds are listening.

## mike (`crates/mike/src/main.rs` dispatch → `crates/mike/src/serve/` server)

![Animated boot log of mike serve: fast paths, dispatch, config and tracing, AppState::new, the pre-bind startup sequence, 27 worker entry points with their default gates, the three listeners, and a SIGTERM shutdown bounded by the 3s, 10s and 60s deadlines](animations/boot-and-shutdown.svg)

`main()` answers `--version` and `--build-info`, runs the fleet hook invocations and applies `umask(0o077)`, then parses `Cli`, records the selected config file (`user_config::observe_selected`) and matches the subcommand. The binary does not load a `.env`; the development scripts export the checkout's environment themselves, and an existing `.env` is imported explicitly with `mike import-dotenv`.

**A bare `mike` is not always a server.** With no subcommand, `cli::bare_dispatch_target(std::io::stdout().is_terminal())` decides: a TTY stdout opens the ratatui TUI (`mike::tui::run`), a non-TTY stdout serves headless (`mike::serve::run`). `mike serve` always serves regardless of the terminal. The remaining subcommands short-circuit before any of the server sequence:

Before `Cli::parse()`, `main()` also answers `--version`, `--build-info`, and the `fleet background-hook`, `fleet receipt-hook` and `fleet timed-run` invocations (plus `fleet cargo-background-hook` and `fleet build-slot`, which seats started by older binaries still call), then sets `umask(0o077)`.

| Subcommand | Goes to | Notes |
|---|---|---|
| `serve` | `mike::serve::run` | steps 1–23 below |
| `claude` | `mike::claude::run` | `claude` CLI wrapper that injects `ANTHROPIC_BASE_URL`; trailing args pass through |
| `spawn` | `mike::launch::cli::run` | `open` · `kill` · `list` · `doctor` · `warm` · `fork` · `templates` · `reap`; exits with the returned code. See [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md) |
| `fleet`, `discover` | `mike::launch::fleet::run`, `mike::launch::fleet::discovery::run` | fleet control and discovery |
| `setup`, `database`, `mcp`, `db`, `service`, `uninstall`, `doctor` | `mike::setup::command::run`, `mike::setup::cli::run`, `mike::setup::mcp::run`, `mike::db_provision::run`, `mike::service::run`, `mike::uninstall::run`, `mike::doctor::run` | install, database provisioning, MCP registration, service management and diagnosis |
| `claude-code`, `features`, `thread`, `forward`, `config` | `mike::claude_code::run`, `mike::feature_presets::run`, `mike::work_threads::run`, `mike::forward::run`, `mike::user_config::run` | Claude Code integration, feature presets, work threads, the forward sidecar, the user config file |
| `export-analysis-corpus` | `mike::analysis::export_analysis_corpus` | pure static-table dump, no config or DB |
| `print-config`, `migrate-check`, and the backfill/maintenance verbs | `mike::config::subcommands::run` | `ConfigCommand` is `#[command(flatten)]`ed into `Command`, so these stay top-level rather than sitting under `config` (which is the user config file) |

`mike --help` lists the full set; the `Command` enum is in `crates/mike/src/cli.rs`.

```mermaid
flowchart TD
  Start([process start]) --> Fast[version, build-info and fleet hook fast paths\numask 0o077]
  Fast --> Cli[Cli::parse — clap]
  Cli --> SubCheck{subcommand?}
  SubCheck -- "claude / spawn / export-analysis-corpus\nprint-config / migrate-check / backfills" --> SubRun[short-circuit handler]
  SubRun --> Exit0([exit])
  SubCheck -- "serve" --> Cfg
  SubCheck -- "none" --> Bare{stdout is a TTY?}
  Bare -- yes --> Tui[tui::run — ratatui TUI]
  Bare -- no --> Cfg
  Tui --> Exit0
  Cfg[config::load — figment chain\ndefaults < config file < MIKE_* env < CLI\n+ listener_policy::validate] --> Owner[stack::DaemonOwner::acquire_unless_smoke_run\ninstallation ownership]
  Owner --> Trace[tracing_init::init_tracing_and_log_startup\njson or pretty format\n+ optional OTel layer\n+ optional daily file layer]
  Trace --> Control[stack::ControlServer::bind\nonly when this process owns the installation]
  Control --> State[AppState::new_with_shutdown\noptional pg pool, store, channels, tracker, shutdown token]
  State --> Seq[startup_sequence::run_startup_sequence]
  Seq --> LoopWarn[loopback warnings\nnon-127.x proxy or inspect addr]
  LoopWarn --> BuildIdentity[startup::record_build_identity\nrecord build and code defaults when changed]
  BuildIdentity --> Fleet[install_fleet_files + spawn_bundle_retry\n+ feature_presets::apply_pending_at_start]
  Fleet --> StartupSweep[startup::run_startup_session_sweep\none-shot, gated on sweep_at_startup = false]
  StartupSweep --> StateBoot[startup::run_client_stages_reload\n+ state_boot::load, record_boot, set_current_boot, spawn_writer\nstate rows and session toggle freezes read back before the bind]
  StateBoot --> MailboxReload[startup::run_mailbox_reload\nreload pending mailbox messages into reminder queue]
  MailboxReload --> ComposableWarmup[startup::run_composable_session_warmup\nwarm in-memory composable_session_index]
  ComposableWarmup --> Banner[observability::banner::emit_startup_banner]
  Banner --> Listen[change_feed::spawn_change_feed\n+ db_listener::spawn_listener\nPostgres LISTEN/NOTIFY -> ProxyEvent::RowChanged]
  Listen --> StateLive[machine_join::start_heartbeat\n+ state_live::start: reload settings in force,\nboot_live writer, state cache refresher, worker hours flusher]
  StateLive --> Workers[workers::spawn_background_workers_unless_smoke_run\n27 spawn calls; spawn-time or per-tick gates]
  Workers --> Obs[observability_tasks::spawn_observability_tasks\npruner + gauges + memory ticker + cap manager]
  Obs --> Bind[listeners::bind_and_log\n:9988 proxy + :9989 inspect\n+ :9990 SPA when spa_enabled]
  Bind --> Ready[announce_ownership\nservice token + control socket ready]
  Ready --> Signal[shutdown::install_signal_handler\nSIGINT/SIGTERM/SIGHUP -> cancel token]
  Signal --> HardBackstop[spawn hard-exit backstop task\nSHUTDOWN_HARD_DEADLINE_SECS = 60]
  HardBackstop --> Serve["axum::serve x 2 (proxy, inspect)\n+ SPA future: serves when bound,\notherwise awaits cancel as a no-op\ngraceful shutdown starts +3s after cancel"]
  Serve --> Join["tokio::select!\nserve_join (tokio::try_join! all three futures)\nraced against GRACEFUL_DRAIN_SECS = 10\ntimed from the cancel signal"]
  Join --> Writes[wait pruner / gauges / db-pool\nthen attempt held capture writes]
  Writes --> Drain[drain tracker; attempt writes still open\nas cut off; flush OTel]
  Drain --> Done([exit — hard backstop aborted])
```

### Numbered steps with citations

`serve` is a directory, not a file: `serve/mod.rs` holds `run()` and calls into `startup_sequence.rs`, `workers.rs`, `observability_tasks.rs`, `listeners.rs`, `shutdown.rs` and `tracing_init.rs`. Steps 1–23 all happen inside `serve::run`.

1. **`config::load(overrides)`** — first line of `serve::run` (`serve/mod.rs`). Figment chain: defaults < the installation's `config.toml` < `MIKE_*` env < CLI flags. The runtime source of truth for toggles and settings is `/settings`. `listener_policy::validate` then refuses non-loopback binds unless `unsupported_allow_remote_listeners` is set.
2. **Installation ownership** — `stack::DaemonOwner::acquire_unless_smoke_run`. A `smoke_run` process only observes; any other process takes ownership of the installation and gets an `instance_id` and `boot_generation`, which are written into the config.
3. **`tracing_init::init_tracing_and_log_startup(&config)`** — `serve/tracing_init.rs`. Builds three optional pieces and installs one subscriber:
   - **File layer** — only when `config.log_dir` is set. A daily-rotated `tracing_appender::rolling::Builder` with `filename_prefix("mike")` and `filename_suffix("log")`, so the files are `<log_dir>/mike.YYYY-MM-DD.log`. Retains `config.log_max_files`.
   - **OTel layer** — only when `config.otel_endpoint` is set.
   - **Format** — two branches by `config.log_format` (`"json"` vs pretty). The registry-level `EnvFilter` uses `RUST_LOG` when set, else `config.log_level`.

   Returns `TracingGuards`, whose `otel_provider` is flushed at the OTel flush step.
4. **Control socket** — `stack::ControlServer::bind`, only when this process owns the installation (not for a `smoke_run`).
5. **`AppState::new_with_shutdown(config, shutdown).await`** — the big one: initializes persistence when configured, builds the in-memory store, channels, `TaskTracker`, `CancellationToken`.
   **Machine join (#628), `serve/machine_join.rs`.** With persistence on, `run` reads the machine uuid from `machine.json` (`machine_identity::load_default`, which creates it) and calls `machine_state::join`: one transaction writes the `projects.machines` row (named after the hostname on insert only, `<host>-<4 hex>` when another machine has that name; an operator's name is kept), marks every provider this build knows in `projects.machine_capabilities`, and deletes this machine's `llm.worker_leases` rows for roles not in `worker_roles::names()`. It then sets the persist handle's host machine, the one host-machine handle every reader uses. `serve::run` joins first, through `machine_join::join_then`, and runs the rest of `serve` only after the join succeeds. A failed join stops `serve` ("mike could not join this machine to the database, so it will not start") before the startup sequence, the workers and the bind. Every session row is stamped with this host machine (#630, `PersistHandle::sighting`), so a handle with no joined machine cannot admit a session. A smoke run joins too. Without persistence there is no join and no heartbeat. What the machine state is for: [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-machine-state-decides-where-work-runs).
6. **`startup_sequence::run_startup_sequence(&state).await`** — the next steps (through `change_feed` and `db_listener`) are its body, in order.
7. **Loopback warnings** — `warn_on_non_loopback_binds`, one check per bind (`proxy_listen_addr`, `inspect_listen_addr`). Logs `tracing::warn!` when the address doesn't start with `127.` or `localhost`.
8. **`startup::record_build_identity(&state).await`** records changed build identity and code defaults (skipped without persistence or in smoke mode). Next, `install_fleet_files` copies bundled fleet files into the home directory (a failure only logs a warning), then `startup::spawn_bundle_retry` starts the evaluation-bundle publication retry task when a publisher is present, and `feature_presets::apply_pending_at_start` applies a feature preset chosen at install time (env or config file) if one is pending.
9. **`startup::run_startup_session_sweep(&state).await`** — one-shot session sweep gated on `sweep_at_startup`, which defaults `false`; also skipped in smoke mode. When enabled, deletes sessions older than `default_ttl` via `PersistHandle::sweep_expired_sessions`. Runs once per process start before the listeners bind, where no live traffic can compete for the sessions row lock. Then `startup::run_client_stages_reload` reloads the stages each session's client declared in the last 7 days into `client_stages::DECLARED`.

    **The state boot (temet-ai/mike#632), `serve/state_boot.rs`.** Three calls, all before the workers start and before the listener binds:
    - `state_boot::load` installs the database as the source of `state_store::session_memos()` and of the worker memo store, and the lesson cache's `LessonRelevance` (whose `SessionHoldings` carry the held lessons into every later snapshot). Then, under a 5 s deadline, it reads this machine's `state.llm_links` (into `llm::link_state::restore`) and `state.llm_limiter_windows` (into `llm::limiter::persist::restore`); the memos and held lessons (`memory.lesson_holdings`) of every session with a memo updated or a lesson held in the last 24 h, which it marks primed (filter replays only for the 256 sessions whose replay was written last; a session with an older replay is left for its first request to prime); every unexpired `client_take` row (#631's), whatever its age; all `state.worker_memos`; and the newest held-block root of each session with a `requests.injected_blocks` row seen in 24 h (`recent_held_blocks` → `held_blocks::restore_many`). Past the deadline it logs and goes on: what is not loaded is primed on demand. Inside the same 5 s, `toggle_freeze::boot_load` (#629) loads this machine's rows of `state.session_toggle_freezes` frozen in the last 30 days into `session_toggle_cache`, so a session that made its first request before the restart keeps its toggles; a failed or timed-out load logs `toggle_freeze_unloaded` and those sessions freeze again from the settings in force.
    - `state_boot::record_boot` inserts the `state.boots` row for the joined machine (machine, build, boot generation, embedded migration version, database tier, the links it found open, `boot_load_ms`). Skipped by a `smoke_run`. `run_startup_sequence` then calls `mike_state::set_current_boot(boot_id)` (#629), which names the boot to every reader of `current_boot()`: worker records, declined workers (which wait up to 120 s for it), the toggle freeze and Wright check runs.
    - `state_boot::spawn_writer` starts the process's `StateWriter` on the task tracker, with its own stop token (not in a `smoke_run`, which keeps its state in memory). Before it starts, the write queue keeps nothing.
    - After the startup sequence returns the boot id, and before the workers start, `machine_join::start_heartbeat` awaits one `first_beat` (a failure is logged and boot goes on) and spawns the heartbeat, which sets `state.boots.heartbeat_at` every 60 s straight on the pool until shutdown. Skipped by a `smoke_run` and when no boot row was written. The first beat lands before any worker asks for a lease; a machine whose last successful beat is over 120 s old holds no worker role.
    - Then `state_live::start` (#629, `serve/state_live.rs`; skipped by a `smoke_run` and without persistence) reloads the settings in force now that the machine has joined (`InForce::reload`, so the loaded rows include this machine's `config.machine_settings`), installs the credit writer, records the expected worker names (`worker_specs::expected_names`), and spawns three tasks: `boot_live::run`, which waits for the boot id and writes the boot row's live facts (known roles, expected workers, settings version, restart-pending keys, listener and feed) whenever one changes, including any listener or feed transition seen before the boot row existed; `cache::run_refresher`, which reads `state.mike_now` and `state.worker_roles` into the `MikeState` cache at once, then on each settings publish, on each `cache::poke` and every 30 s; and `hours::run_flusher`, which adds the worker hour counts once a minute and prunes rows older than 30 days once an hour.
10. **`startup::run_mailbox_reload(&state).await`** — reloads pending cross-session mailbox messages into the in-memory reminder queue so a restart between a message being queued and delivered does not strand it. It first releases mail that was claimed over five minutes ago and never delivered (`release_abandoned_claims`), the mark of a process that stopped between the two; a younger claim can be another machine delivering now, so when boot finds such claims it looks again after 310 s and queues those that were never delivered (`reload_once_claims_are_old`); a proxy that stays up has the mailbox reaper release them. Then bounded queries for unclaimed and redelivery rows; skipped without persistence or in smoke mode.
11. **`startup::run_composable_session_warmup(&state).await`** — warms the in-memory `composable_session_index` from the durable ledger's main-lane rows, so a restart mid-session doesn't re-arm the composer for a session already templated once.
12. **`observability::banner::emit_startup_banner(&state).await`** — operator banner: every byte budget, pool dim, persistence row count.
13. **`change_feed::spawn_change_feed` and `db_listener::spawn_listener`** — the change feed subscribes to `event_tx` and attaches to the persistence handle, and its pump reports `alive` (`mike_state::feed`); the listener is Postgres `LISTEN proxy.row_changed` and the config channel → re-broadcast on `event_tx`. The listener reports `connecting`, `connected` or `backing_off` (`mike_state::listener`), asks for a settings reload when it connects or reconnects, and while it is not connected the config reloader reloads every 30 s. `ChangeFeed::is_fed()` reads false until the listener connects, so the workers that wait on the feed poll at their fixed interval until then. No-op when persistence is disabled.
14. **`workers::spawn_background_workers_unless_smoke_run(&state)`** — 27 worker entry points. Some gate spawning; others spawn when persistence is present and check their work gate on each tick. `config().smoke_run` skips all of them. The table below is the full list.
15. **`observability_tasks::spawn_observability_tasks(&state)`** — `store::retention::spawn_pruner` (in-memory store pruner, driven by `state.retention()`), `metrics::spawn_store_gauge_updater`, `state.spawn_db_pool_gauge_updater()`, `observability::ticker::spawn_memory_ticker` (5s), and `memory_cap::manager::spawn_cap_manager` (RSS ceiling; polls `read_max_rss()` + `MemoryBreakdownView` and sheds in priority order when RSS crosses the high-watermark, observation-only when `rss_ceiling_bytes = 0`). The first three return `JoinHandle`s that step 19 awaits.
16. **`listeners::bind_and_log(state)`** — called through `machine_join::bind_when_joined` (#630), which with persistence on calls `require_joined_machine` right before the bind: a handle with no joined machine stops `serve` ("this mike has no joined machine, so it would create sessions with no machine; it will not serve"), so mike never binds the proxy port without one. Then it always binds `:9988` (proxy) + `:9989` (inspect); either failing aborts startup. Binds a third, `:9990` (SPA), only when `state.config().spa_enabled` is true — it is true by default; `scripts/start-proxy.sh` and the `mike-stack-proxy` unit set `MIKE_SPA_ENABLED=0` so `vite dev` owns the port instead. A failed SPA bind aborts startup the same way; a disabled one yields `None` and startup continues.
17. **Build routers** — in the same call. `proxy_router(state.clone())` (`/v1/{*rest}` and `/v2/{*rest}`), `inspect_router(state.clone())` (defined in `api::manifest`), and `spa_router(state)`, which is `inspect_router(state).merge(spa::spa_router())` — so **the SPA bind serves the entire `/api/*` surface too**, not just the embedded SvelteKit build. The `api::host_guard` Host/Origin middleware wraps the inspect router, and therefore applies on both `:9989` and `:9990`. It is not authentication; see [`SECURITY.md`](SECURITY.md). The SPA router is built regardless of whether the SPA bind is enabled.
18. **Announce ownership** — `announce_ownership`. When this process owns the installation it publishes the service token (with the inspect port) into the state directory and marks the control server ready with the bound addresses; a `smoke_run` logs that it takes none of these.
19. **Signal handler** — `shutdown::install_signal_handler`, spawned as its own task by `serve_until_shutdown`. Listens for SIGINT, SIGTERM **and SIGHUP** (a closed controlling terminal), and flips the shared `CancellationToken`. It also returns quietly when the token is cancelled from inside the process, logging that no OS signal was involved.
20. **Hard-exit backstop** — `spawn_hard_deadline_backstop`, spawned right after the signal handler. Awaits `shutdown_token.cancelled()`, then sleeps `SHUTDOWN_HARD_DEADLINE_SECS = 60` and calls `std::process::exit(1)` if the graceful sequence hasn't already returned. A healthy shutdown returns from `run` first and the runtime aborts this task before the timer fires.
21. **Serve and drain race** — `race_serve_against_drain_deadline`. The proxy and inspect binds each get a real `axum::serve(...).with_graceful_shutdown(...)` that waits a further **3s** after cancellation before signalling axum to stop accepting connections and begin graceful shutdown. The 3s wait is not a connection force-close deadline. The SPA slot is always present in the join but is only a real `axum::serve` when the bind is enabled — when disabled it is a bare future that awaits cancellation and resolves `Ok(())`. The three are joined with `tokio::try_join!` inside `serve_join`, raced via `tokio::select!` against a `drain_deadline` of `shutdown_token.cancelled()` then **`GRACEFUL_DRAIN_SECS = 10`**, timed from the cancel signal, not from process start. If the deadline wins, a `warn!` is logged and the serving future is dropped and teardown proceeds; the remaining connections are ultimately closed when the runtime exits.
22. **Shutdown drain** — `serve_until_shutdown` cancels the token again (no-op if already cancelled) and awaits the signal task. Back in `run`, once `serve_until_shutdown` returns, `state_boot::stop_writer()` cancels the `StateWriter`'s own token, so writes made while the listeners served their last requests are still saved. The writer then flushes its dirty keys for up to 5 s inside the tracker drain, counts and logs each key it could not save, and writes `stopped_at` and `unsaved_at_stop` to its `state.boots` row; a put after its final take is refused and counted in `/api/health`'s `unrecorded_state_writes`. A serving error returns from `run` at this point. On successful serving shutdown, `wait_for_observability_tasks` awaits the pruner, store gauge and db-pool gauge handles with a `tokio::time::timeout` of **30s each**. `drain::finish_captures` then persists held captures, closes the tracker and waits for up to **30s**, in which streams that are still running can end and be recorded whole, and last attempts to write the captures that are still open as aborted.
23. **OTel flush** — `tracing_init::flush_otel(guards.otel_provider)`, a no-op unless `otel_endpoint` was set at boot.

Requests that wait for a retry are tried again from the start of the drain, and `serve` waits up to 10 s more for them before it flushes (`capture_retry::hurry_retries_at_stop`); one that is still not recorded makes the exit non-zero. A hard stop can lose Claude request captures that were still in memory. A restart does not rewrite legacy `Pending` request rows. See [request capture](REQUEST_FLOW.md#request-capture-one-write-per-request) for the current write path.

### Background workers and their gates

These entry points are called from `serve/workers.rs` in this order. The gate column distinguishes spawn gates from work gates inside already-running tasks. Defaults below are code defaults, before boot overrides and persisted settings; an enabled default does not guarantee that its dependencies are available. Toggle defaults come from `FeatureToggles::default()` in `crates/mike-base/src/feature_toggles/mod.rs`. `/settings` exposes runtime settings, while `TOGGLE_META` records whether a toggle is immediate, live-disable, or restart-bound. OpenRouter-backed workers are marked below; embedding and database destinations are separately configurable, so this is not a whole-process egress inventory.

| Worker | Gate | Default | Notes |
|---|---|---|---|
| `lesson_worker::spawn_lesson_worker` | persistence present; the work is gated each tick by the `lesson_worker` toggle | **on** | Installation upkeep once per nightly hour and expired lessons, both on the machine that holds `lesson_upkeep`; vector repair and lesson relevance on every machine |
| `lesson_worker::cache_worker::spawn_lesson_cache` | persistence present; refreshes after the first are gated by the `lesson_worker` toggle | **on** | Refreshes the lessons that sessions are given, when a lesson changes and every 30 s. Calls no embedder |
| `lesson_worker::consolidation_worker::spawn_lesson_consolidation` | persistence, a host machine and a boot row; the `lesson_worker` toggle each pass. Embedding needs a reachable embedder, the nightly step does not | **on** | Two slots. Claims projects in `state.project_work`, embeds their raw lessons and moves them to daily, and daily ones to long-term at night |
| `resync::worker::spawn_resync_worker` | `db_resync_enabled` boot config, `db_resync` toggle, both database URLs; not booted on local fallback | **on** | Drains the local fallback database into the primary database; does not reconcile the in-memory store |
| `embed_worker::spawn_embed_backfill` | persistence present; embedding calls require `embedding.enabled` | embeddings **off**; loop runs | Backfills embeddings against an Infinity server, `http://127.0.0.1:7997` by default — local unless that URL is repointed. Also reaps idle open turns. Embedding calls have a circuit breaker (3 failures, 300s–3600s backoff) |
| `semantic::spawn_semantic_worker` | persistence present; the work is gated each tick by the `semantic_context` toggle | **on** | Embedder checks, semantic items, chance floors, the pattern tagger and drift. Every embed call is refused unless the embedder URL is loopback (`semantic.allow_remote_embedding` off), so it sends nothing off the machine by default |
| `judge_worker::spawn_judge_worker` | `judge_worker` toggle and persistence | **off** | **OpenRouter-backed** — calls OpenRouter (`https://openrouter.ai/api/v1`). Also runs the immediate-judging subscriber (`turn_judge.immediate`) and drains `eval.rejudge_runs` under the daily cap |
| `dossier::worker::spawn_dossier_builder` | persistence present; the work is gated by the `dossier_builder` toggle | **off** | Builds `memory.turn_facts` and `memory.dossier_entries` for closed operator turns; local only |
| `memory_keeper::worker::spawn_memory_keeper` | `memory_keeper` toggle and persistence; the work needs the `memory_keeper_cards` lease | **off** | Builds `work.thread_cards` for open work threads every 10s when `thread_card_sources` moves, and once a minute for notes, promises and verdicts. Re-checks the toggle each tick and *exits* when it goes off; turning it back on needs a restart. Local only |
| `steerer::spawn_steerer_fleet` | `steerer` toggle | **off** | **OpenRouter-backed** — builds an `OpenRouterClient`; does not spawn if the client cannot be built |
| `quiescence_worker::spawn_quiescence_worker` | persistence present; the reply labeller is gated by the `steerer` toggle, the lesson proposer by `judge_lessons` | work **off**; loop runs | **OpenRouter-backed** — spawns the `reply_label` and `lesson_proposer` session jobs, and runs the lesson proposer's tick every 60s. An idle session is judged by the steerer fleet, from a step `steering_intake` queues for the quiet deadline |
| `judge_worker::spawn_session_judge_worker` | `session_judge` toggle, persistence | **off** | **OpenRouter-backed** — its own `OpenRouterClient` with `LlmRole::SessionJudge` |
| `mailbox_reaper::spawn_mailbox_reaper` | persistence present | on | Releases mail claimed over five minutes ago and never delivered; tells senders and dead-letters what stayed undelivered; closes launches whose session ended, was reaped, or never reached mike within a day |
| `work_registry_worker::spawn_work_registry_worker` | persistence present | on | Reconciles work-item attention every 60s; only sends mailbox attention when `work_registry.wake_mode` is `deliver` and the item is recent |
| `eval_metrics::spawn_eval_metrics_worker` | persistence present; the work is gated by `eval.rollup.enabled` | on | The daily rate rollup and the alarm evaluation. SQL only; no LLM call |
| `cross_session::spawn_cross_session_worker` | persistence present | on | Keeps the snapshot of the fire thresholds in force; on each new rollup generation runs the threshold pass for the monitor-over-sleep steerer (`guard.threshold.mode`, default off) and the directive proposer (`directive_proposer` toggle, default off). SQL only |
| `channel_link_sweep::spawn_channel_link_sweep` | `channel_link_sweep` toggle, persistence | **on** | Re-checks the toggle each tick and *exits* when it goes off — flipping it back on in the UI needs a restart |
| `proxy::remote_control::spawn_repush_sweep` | persistence present | on | Every 10s retries eligible pending reminders for sessions with an open Remote Control stream |
| `workspace_reaper::spawn_workspace_reaper` | persistence present | on | Expires workspace roster registrations whose lease lapsed |
| `session_state::sweep::spawn_session_lifecycle_sweep` | persistence present; each pass needs the `session_lifecycle` lease | on | Hourly, first pass at boot: ends sessions with reason `lapsed` that have shown no request, heartbeat or lease renewal for 24 h, then fills `kind` for sessions that have none |
| `retention_worker::spawn_retention_sweep_worker` | `retention_sweep` toggle, persistence | **on** | See below |
| `seat_memory_worker::spawn_seat_memory_worker` | `seat_memory_index` toggle and persistence; the work needs the `seat_memory_index` lease | **off** | Refreshes `memory.seat_memory_items` from `memory.seat_memory(project)` when the `seat_memory_sources` generation moves, checked every 30 s, and every 30 minutes as a backstop. Re-checks the toggle each tick and *exits* when it goes off; turning it back on needs a restart. Local only |
| `knowledge_scan::spawn_knowledge_scan` | persistence present; `CLAUDE_CONFIG_DIR` or `HOME` set | on | Every 120s reads the Claude home's memory and skill files into project knowledge. Local only |
| `steerer::reply_label::demotion::spawn_steerer_demotion` | persistence and a steering service | on | Every 600s runs the steerer demotion check |
| `launch::fleet::display::spawn_fleet_display` | persistence present | on | Every 20s refreshes the display of running or stopping fleets on this machine; also starts the fleet retrospective worker |
| `change_record::watch::spawn_change_record_watcher` | persistence present; watching is gated by the `change_record` toggle | **off** | Supervises one watcher per known checkout; it watches while the `change_record` toggle is on |
| `launch::fleet::brief_version::spawn_brief_refresh` | persistence present | on | Every 30s refreshes the task-list version line of running fleets' briefs on this machine |
| `launch::cli::spawn_queue_replay` | persistence present | on | One-shot: replays the local launch-ledger queue into the database at start |
| `api::handlers::spawn_health_refresher` | persistence present | on | Every 60s refreshes the stored health report |
| `machine_probe::spawn` | persistence present | on | The machine probe pass (#628): probes this machine's CLIs, keys and endpoints at once (the first pass of the boot), then every 10 minutes and on failure nudges, and writes `projects.machine_capabilities`. Calls OpenRouter's `GET {base}/key` when a key is set |
| `db_cost::spawn_db_cost_monitor` | persistence present | on | Samples database cost on `db_cost.interval_secs` (at least 30s) |
| `scheduled_jobs::spawn_scheduled_jobs` | one task per entry in `scheduled_jobs::JOBS`; each reads its own `<job>.enabled` setting every tick; needs the working directory | **on** | Runs scripts from the proxy's working directory (the checkout it was started in) under `nice` with a per-job time limit; no LLM call. No scheduled job runs Python: `learning-promote` and `learning-audit` are `sh` wrappers that `exec` `mike learning promote` and `mike learning-audit` (binary: `MIKE_BIN`, else beside an installed package, else `mike` on PATH, else `~/.local/bin/mike`). Per machine, no lease: `learning_promote` (`scripts/learning-promote`, hourly at :30 from 20:30 to 03:30 UTC, 15 min, writes each project's `.claude/rules/mike-lessons.md` into this machine's project checkouts and their linked worktrees, and its skills into the checkouts) and `lessons_commit` (`scripts/lessons-commit`, daily 01:30–03:59 UTC, 10 min, commits `.claude/lessons` in this checkout). One machine per database, by a lease in `llm.worker_leases` renewed every tick: `learning_audit` (`scripts/learning-audit --weekly --sync`, Monday 01:00–06:59 UTC, 30 min) and `usage_audit` (`scripts/usage-audit.sh`, Sunday 06:00–10:59 UTC, 30 min; exit 1 is an alarm, a finished run). Failures back off 30 min doubling to 4 h. A working directory with no `scripts` folder (an installed mike) runs none of them and takes no lease; each job reports `unavailable`. State is on `GET /api/scheduled-jobs` and the `scheduled_jobs` row of `/api/capabilities` |
| `project_review::worker::spawn_project_review` | persistence; each tick needs the `judge_lessons` toggle, a host machine, a boot row and a machine that can run `judge_lessons.model` | **off** | One slot, every 15 minutes. Reviews the lessons of each project with 20 new verdicts, from its last review on; one model call a review, to the provider of that model |
| `parts::spawn_jobs` | each job's own gates | per job | Starts the jobs that parts declare in their `part.rs` ([ADR 0005](adr/0005-parts.md)), in the order of `crates/mike/src/parts.rs` |

Each OpenRouter-backed worker above also needs the role's lease in `llm.worker_leases` on every tick (see [`SCHEMA.md`](SCHEMA.md), `llm.worker_leases`): when two proxies share a database, only the machine holding a role's lease runs it, and the other skips the tick. The roles are `judge_worker` (turn judge and its immediate subscriber), `session_judge`, `eval` (the reply labeller), `steerer` (steerer fleet: its intake and every step, idle sessions included) and `lesson_proposer` (proposer, topic pass and skill author pass). The project-knowledge embedding sweep of `embed_worker` is leased the same way under the role `knowledge_embedding`, and only while embedding is enabled on that machine; at start it also rewrites knowledge embedding keys that still carry a server address to the host-independent key.

The table includes both toggle and dependency gates. The toggles it leaves out gate the request or response path rather than a spawned task — `reminders`, `recall_injector`, `weasel_intercept`, `reminder_on_token`, `agent_lessons`, `self_identity_reminder`, `workspace_briefing` and `workspace_capture_registration` are read per request (see [`REQUEST_FLOW.md`](REQUEST_FLOW.md)), `harvester` is read per response in `proxy/response/streaming.rs`, and `mailbox_redelivery` governs redelivery rather than a worker. `prompt_assistant` gates the prompt-assistance API. The full set, with each toggle's default, lives in `feature_toggles::FeatureToggles`,.

### The proxy does delete sessions

`retention_sweep` defaults **on**, and `run_retention_sweep_tick` calls `PersistHandle::sweep_expired_sessions(default_ttl, now)` on every tick, deleting sessions older than the TTL along with a batch of orphaned mailbox messages. `default_ttl` defaults to `"365d"` (`config/proxy_config_defaults.rs`), so sessions already older than that TTL are eligible as soon as the sweep runs. `sweep_at_startup` — the separate one-shot at step 7 — defaults `false`. Disabling the periodic worker exits its loop; turning it back on requires a restart.

## mike-mcp (`crates/mike-mcp/src/main.rs`)

```mermaid
flowchart TD
  Start([process start]) --> Arg{first argument?}
  Arg -- "list-tools" --> LT[render_tools_text / render_tools_json\nprofile defaults to FULL here\n--core / --full / --json]
  LT --> Exit0([exit 0 — never starts a server])
  Arg -- "serve / --core / --full / none" --> Trace[tracing init -> stderr only\nstdout reserved for JSON-RPC]
  Trace --> Url[resolve MIKE_INSPECT_URL\ndefault http://127.0.0.1:9989]
  Url --> Profile[resolve_server_profile\nCLI flag > MIKE_MCP_PROFILE > Profile::default = core]
  Profile --> Session[resolve optional CLAUDE_CODE_SESSION_ID]
  Session --> Run[run_stdio_server base_url, profile, session_uuid]
  Run --> Loop[(rmcp stdio loop\nread JSON-RPC from stdin\nwrite responses to stdout)]
  Loop -. "initialized + session ID + channel opt-in" .-> Push[channel push loop\nmail notifications over MCP]
  Loop --> Done([Claude Code closes stdin -> exit])
```

### Numbered steps with citations

1. **Argument dispatch** — a `match` on the first argument, before tracing is even initialised. `list-tools` prints the catalogue and returns `Ok(())` without starting a server or contacting the inspect API; `serve` (optionally `--core`/`--full`), a bare `--core`/`--full`, or no argument at all fall through to the stdio server. Anything else is an error.
2. **`list-tools` branch** — accepts `--json`, `--core` and `--full`. **Its default profile is `Full`**, which is the opposite of the server's default, so `mike-mcp list-tools` lists the complete catalogue and `mike-mcp list-tools --core` lists what a default server session actually ships. Inspect the catalogue for the binary you actually launch with `mike-mcp list-tools --core --json` and `mike-mcp list-tools --full --json`. To inspect this checkout, use `cargo run -p mike-mcp -- list-tools --core --json` (or `--full`). Installed binaries can lag source; the profile filters advertised schemas, not the by-name dispatcher.
3. **Tracing init** — `tracing_subscriber::fmt()` with `.with_writer(std::io::stderr)`. Writing to stderr is critical — a single byte on stdout corrupts the JSON-RPC stream.
4. **Resolve inspect URL** — `MIKE_INSPECT_URL`, default `http://127.0.0.1:9989`. That API has no authentication; an inspect listener reachable beyond loopback exposes capture data and mutation endpoints, so its bind and network access matter; see [`SECURITY.md`](SECURITY.md).
5. **Resolve tool profile** — `resolve_server_profile`. `core` (lean) vs `full`, selected by CLI flag > `MIKE_MCP_PROFILE` env > `Profile::default()`, which is `core`; see [issue #133](https://github.com/temet-ai/mike-private/issues/133).
6. **Resolve session and start stdio** — reads optional `CLAUDE_CODE_SESSION_ID`, then calls `run_stdio_server(base_url, profile, session_uuid).await` in `mike-mcp/src/server.rs` (re-exported by `lib.rs`). Runs the rmcp 3.1 stdio transport (`rmcp = { version = "3.1", features = ["server", "transport-io", "macros"] }` in `crates/mike-mcp/Cargo.toml`) against the `tools/` catalogue/dispatcher and `resources.rs`. After initialization, MCP channel push starts only when the session ID is present and the parent Claude invocation opted into `server:mike`; otherwise existing Remote Control and next-request delivery paths remain available (`server::on_initialized`, `channel::client_opted_into_channel`).
7. **Exit** — when Claude Code closes the stdio connection.

## Notes

- The two crates do **not** share an in-process call graph. mike-mcp talks HTTP to the inspect API, which is why a workspace-only crate dependency graph (e.g. `cargo depgraph --workspace-only`) shows almost nothing connecting them.
- For per-request flow (what happens when a `/v1/*` POST lands, or an inspect handler runs), see [`REQUEST_FLOW.md`](REQUEST_FLOW.md). For the bridge's tool surface, see [`MCP_BRIDGE.md`](MCP_BRIDGE.md).
- `weasel_intercept` config, `agent_instances` init, and DB write hooks are not directly called from `main.rs` — they are wired inside `AppState::new` or the respective subsystem modules. They do not appear as discrete startup steps in the binary entry point.
