---
title: Database Schema Reference
status: active
created: 2026-05-01
updated: 2026-12-29
summary: Reference for mike's multi-schema Postgres database — tables, columns, FKs, indexes, views, and triggers. The migrations are the source of truth.
---

# Database Schema Reference

**Scope:** this is a maintained reference, not an exhaustive generated schema dump. It
documents tables by domain. Where a definition here disagrees
with `crates/mike-base/src/store/persistence/migrations/`, the ordered migrations are authoritative.

The proxy's Postgres database captures, persists, and exposes every Claude API request that flows through the
proxy. It exists so operators and future Claude sessions can inspect full-fidelity request/response history,
tool activity, system prompts, diagnostic findings, and agent lifecycles without ever touching the proxy's
in-memory state.

**Schema baseline:** one file — `crates/mike-base/src/store/persistence/migrations/20260604000001_baseline.sql`
— replaced 104 incremental migration files in a clean-break squash (2026-06-04). The baseline defined the
schema as of that date; dozens of incremental migrations have landed on top of it since (new schemas, tables,
columns, and views). The current schema is the baseline plus every migration after it, not the baseline file alone.

**Structure:** tables and vocabulary live in the schema that owns their domain. The read-API
schema is `mike`: migration `20260718000000_rename_claude_proxy_schema_to_mike.sql` renamed
`claude_proxy`, carrying its views and trigger functions with it. Many tables have a bigint
identity primary key; others use natural or composite keys, including `session_judges.attempts`,
`eval.axis_labels`, `sync.cursor` and `sync.id_map`. Read each table's declared key.

Schemas:

| Schema | Domain |
|---|---|
| `projects` | Project metadata |
| `sessions` | Session lifecycle |
| `runtime` | Durable provider identity, bounded common observations and optional diagnostic evidence |
| `messages` | Deduped message-body store + role vocab |
| `system_prompts` | Deduped system-prompt store + block-layout vocab |
| `rules` | Filter rules + volatile-line patterns + kind/action/source vocab |
| `requests` | Request capture + per-request facts + request vocab |
| `responses` | Response capture + stream chunks + response vocab |
| `tools` | Tool invocations + results |
| `agents` | Agent definitions, dispatches, instances + source vocab |
| `overrides` | Prompt overrides + revisions + mode/source vocab |
| `memory` | Operator turns, chunks, lessons + outcome/stage/kind vocab |
| `prompt_kinds` | Prompt-kind classification vocab + per-turn classification facts |
| `session_judges` | Per-session LLM-judge outcome verdicts + outcome vocab |
| `steering` | Steerer definitions + intervention attribution + authority/mode/verdict vocab |
| `mailbox` | Inter-session message delivery + reminder injection tracking |
| `workspace` | Session registration/liveness + append-only coordination-event ledger |
| `launch` | Terminal-launcher attempts, warm templates, runs, backend validations |
| `config` | Runtime-mutable feature toggles + open-keyspace settings overrides |
| `sync` | Local-DB-fallback resync bookkeeping (cursor + id remap) |
| `llm` | Outbound LLM call accounting and captured inputs |
| `remote_control` | Remote Control channels, frames and session links |
| `work` | Work threads, criteria, items and attention tracking |
| `eval` | Evaluation bundles, labels, runs, rates and alarms |
| `wright` | Wright's checks (`checks`), their runs, problems and episodes, and its follow-up register (`followups`, `followup_findings`, `followup_limits`) |
| `mike` | Read-API views and row-change notification functions |

---

## Domain: `projects`

### `projects.projects`

One row per distinct working directory. Root of the cascade chain: project deletion cascades to sessions,
which cascade to requests and everything dependent on them.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `project_path` | `TEXT NOT NULL` | Filesystem path or `(no project)` sentinel |
| `display_name` | `TEXT NOT NULL` | Human-readable label |
| `first_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `last_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `pinned` | `BOOLEAN NOT NULL DEFAULT FALSE` | Exempts from TTL eviction |
| `ttl_override` | `INTERVAL NULL` | Per-project TTL override |
| `pin_created_at` | `TIMESTAMPTZ NULL` | When project was pinned |
| `ttl_override_set_at` | `TIMESTAMPTZ NULL` | When TTL override was set |
| `git_repo` | `TEXT NULL` | Canonical grouping key: basename of the repo working-directory root, captured from the Claude Code env block (`extract::request::extract_git_repo`) |
| `custom_name` | `TEXT NULL` | Operator-set friendly name, distinct from the capture-derived `display_name`; never written by capture upserts or canonicalization |

`git_repo` (migration `20260625000006_projects_git_repo_canonical.sql`) collapses the duplicate project rows a single repo used to accumulate (worktrees, differing parent dirs, display-name truncation) onto one canonical identity per repo. It is a low-entropy natural key, not a content hash, so `idx_projects_git_repo_unique` is a legitimate unique index. Known limitation: two distinct repos sharing a directory basename collapse to one identity — accepted by operator 2026-06-22, no git remote URL available in captured traffic to disambiguate further.

**Indexes:**
- `idx_projects_last_seen`: `last_seen DESC` (BTree) — session rehydration
- `idx_projects_pinned`: `id WHERE pinned = TRUE` (BTree partial) — eviction sweep
- `idx_projects_git_repo_unique`: `git_repo WHERE git_repo IS NOT NULL` (BTree unique partial) — one project row per repo

---

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `project_uuid` | uuid NOT NULL DEFAULT gen_random_uuid() |

The `(no project)` sentinel is seeded once by `20261209110005_seed_no_project_sentinel.sql`, and
`projects.sentinel_id()` returns its id by path, so nothing creates a project row on the request path.
`20261209110006_delete_path_stub_projects.sql` deletes the stub projects that writers used to make from a
passing folder (see `projects.delete_path_stub_projects()` below).

**Project state triggers:**
- `trg_projects_former_name` — AFTER UPDATE OF `custom_name`; `projects.record_former_name()` keeps the old
  name (`COALESCE(custom_name, display_name)`) in `projects.project_former_names` when it changes
  case-insensitively, and removes the new name from that list.
- `trg_projects_locations_generation_upd` — AFTER UPDATE OF `merged_into_id` when it changed; bumps the
  `project_locations` row of `memory.change_generations`.

---

### `projects.location_former_roots`

Added by `20261209110001_project_state_history.sql`. The roots a location had before it moved, so an old
path still selects its project. Written only by the trigger `trg_locations_former_root` on
`projects.locations` and by a machine merge (`carry_location_links` in `machine_merge.rs` copies a folded
location's former roots to the surviving location). A former root carries no machine: readers join the
location's current machine, so a machine merge keeps it resolvable. Read by the project selector
(`project_state/select.rs`).

| Column | Type | Purpose |
|---|---|---|
| `location_uuid` | `UUID NOT NULL` | FK → `projects.locations(location_uuid)` ON DELETE CASCADE |
| `root_path` | `TEXT NOT NULL` | The old root, without a trailing `/`; CHECK not blank |
| `moved_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the location last left this root |

**Primary key:** `(location_uuid, root_path)`. **Index:** `location_former_roots_root` on `root_path`.

---

### `projects.location_origins`

Added by `20270101020108_retrieval_from_later_events.sql` (#718). Every git remote a location had and when mike
first knew it, because `projects.locations.origin_url` holds only the one it has now. Written by the trigger
`trg_locations_origin` on `projects.locations` and by a machine merge (`carry_location_links` in
`machine_merge.rs` keeps the earlier time of the two locations). Read by `project_pairs/folders.sql`, which
learns from it whether two folders are one repository.

| Column | Type | Purpose |
|---|---|---|
| `location_uuid` | `UUID NOT NULL` | FK → `projects.locations(location_uuid)` ON DELETE CASCADE |
| `remote` | `TEXT NOT NULL` | Host and path from `projects.remote_key(url)`, such as `github.com/o/app`; CHECK on that form. The address itself is never kept, because it can hold a user name, a password or a token. An address that does not come down to a plain host and path (a local path, an odd character, a known token prefix) gives no row |
| `first_known_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When mike first knew this remote of this folder. For the remotes that were there before the table: the time of the migration |

**Primary key:** `(location_uuid, remote)`.

---

### `projects.retired_scoped_rows`

Added in `20261219100000_projects_retired_scoped_rows.sql` (#663). The rules, fleets and runs whose `project_path`
named no live project when stage B stopped reading paths, kept whole so nothing is lost.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `table_name` | `TEXT NOT NULL` | CHECK `IN ('rules.rules', 'launch.fleets', 'launch.runs')` |
| `row_key` | `TEXT NOT NULL` | The row's natural key: `rules.rules.uuid`, `launch.fleets.fleet_uuid`, `launch.runs.run_id`. UNIQUE with `table_name` |
| `row` | `JSONB NOT NULL` | The whole row as it was (`to_jsonb`) |
| `reason` | `TEXT NOT NULL` | CHECK `IN ('ambiguous', 'unmatched')`: the machines' locations named more than one project, or none |
| `retired_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

Written by the final reconciliation migrations (`20261219100002`–`100004`) and, until #664 dropped the path columns
(`20261221100001`–`100004`), by `projects.reconcile_scope_row` for a rule an older binary wrote with an unknown path. A rule copied here is soft-deleted (`deleted_at`,
`enabled = false`); a fleet or run stays in place with `project_id` and `location_uuid` NULL, read as no project,
because deleting it would cascade to `launch.run_records` and `launch.fleet_events`. Read by
`project_state::unresolved` (`mike project show --unresolved`), with fleets and runs that have no project.

### `projects.project_former_names`

Added by `20261209110001_project_state_history.sql`. The names a project had before a rename, so an old
name still selects it. Written only by `trg_projects_former_name`; read by the project selector.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `name` | `TEXT NOT NULL` | The old name; CHECK not blank |
| `replaced_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the project last stopped using it |

**Indexes:** `project_former_names_key` UNIQUE on `(project_id, lower(name))`; `project_former_names_name`
on `lower(name)`.

---

### Project state functions

Added by `20261209110002_project_state_functions.sql` and the migrations after it. `project_state::LocationIndex`
applies the rules of `deepest_location` in memory; the test `location_index_matches_sql_function` holds the
two together.

| Function | Returns | What it answers |
|---|---|---|
| `projects.deepest_location(machine uuid, path text, floor text DEFAULT NULL)` | `uuid` | The deepest live location on the machine that holds the path, matched on path-component boundaries (`/repo-two` is not under `/repo`). A `machine:` home matches only its exact root, and so does a container location, unless it is a repository's (`origin_url` is not NULL, `20261231217000`, #891). Never shallower than `floor`. Ties: deepest first, then `location_uuid` |
| `projects.location_holds_projects(location uuid)` | `boolean` | Whether a live location of another project (after merges) sits strictly below this one on the same machine, or the location is a folder of repositories (`repository_origins` is not NULL, `20261231215000`, #884); a container. Derived, never stored |
| `projects.folder_holds_projects(machine uuid, folder text)` | `boolean` | Whether a live location of a project other than a machine home sits at or below the folder. The machine-home placement refuses such folders. The location of a folder of repositories does not count (`20261231215000`, #884) |
| `projects.is_transient_folder(path text)` | `boolean` | Whether the path is a scratch or state folder, which never becomes a location: the SQL twin of `is_transient_folder` in `project_state/transient.rs`, NULL for a NULL path (`20261231221100`, #733). `transient_predicate_matches_breakdown_sql` holds the two together |
| `projects.home_takes_folder(path text)` | `boolean` | Whether the machine's home project may take a session in this folder: not a transient folder, and not a worktree of temet-work's eval runs (`20261231221100`, #733). The SQL twin of `home_takes_folder` in `project_state/transient.rs` |
| `projects.session_is_automatic(resolution text, location uuid)` | `boolean` | Whether a session may be re-placed: any resolution but `operator` (`20261219100007`; the location argument is unused) |
| `projects.claude_project_dir(root text)` | `text` | Claude Code's folder name for a checkout under `<claude home>/projects`: every character that is not an ASCII letter or digit becomes `-` |
| `projects.sentinel_id()` | `bigint` | The id of the `(no project)` sentinel, read by path |
| `projects.delete_path_stub_projects()` | `bigint` | Deletes stub projects (absolute `project_path`, no name, pin, retention or merge, nothing merged into them, and no row in any table with a foreign key to `projects.projects`, read from `pg_constraint` when it runs) and returns the count |
| `projects.unresolved_breakdown(p_machine uuid, p_since timestamptz, p_until timestamptz)` | `TABLE (bucket text, reason text, sessions bigint)` | Where the sessions first seen in the period sit against where the placement rule would put them (`20261217100001`, #633; it replaced `project_state/unresolved_breakdown.sql`). `p_machine` NULL means every machine. Buckets: `unresolved` (reasons `no_machine`, `no_cwd`, `placed_by_parent_or_home`, `under_known_location`, `transient_folder`, `other`), `located` (`placed`, `placed_by_parent_or_home`, `misplaced`, `no_machine`, `no_cwd`, `gone_location`) and `operator`. Read by `mike project show --unresolved`, `scripts/project-breakdown`, `GET /api/projects/{selector}/state` and `state.milestone_measures` |
| `projects.record_former_root()` | trigger | See `trg_locations_former_root` |
| `projects.record_former_name()` | trigger | See `trg_projects_former_name` |
| `projects.rearm_location_replacement()` | trigger | See `trg_locations_rearm_replacement` |

---

### `projects.machines`

Added by `20260920000008_project_knowledge.sql`; the machine-state columns, the name index and the
guard by `20261209100000_machines_state_columns.sql` (#628). One row per machine that runs `mike
serve` against this database, keyed by the identity mike keeps in its state directory
(`machine.json`). The row is the machine's state: its name, its sidecar, and through
`projects.machine_capabilities` what it can run; `state.machine_now` adds whether it is up.

Writers:

- `machine_state::join` (`crates/mike-base/src/machine_state/join.rs`), at every `serve` start
  before the startup sequence. It inserts the row named after the hostname, or `<host>-<4 hex of
  the uuid>` when another machine already has that name (case ignored). On an existing row it only
  fills `host_name` when it is NULL, so a later boot never renames the machine.
- `PersistHandle::rename_machine` (`machine_state/store.rs`), the operator's rename: it sets
  `mike.machine_rename = 'on'` for its transaction and writes `name` with `name_source = 'operator'`.
- `PersistHandle::record_sidecar`, from `/api/health` at most once a minute: `sidecar_version` and
  `sidecar_seen_at`.
- The startup legacy-identity merge (`store/persistence/machine_merge.rs`) renames the legacy row to
  `<name> (merged into <uuid>)`, carries an operator name and the hostname to the current row, and
  copies the legacy row's capabilities where the current row has none.

Registering a location (`POST /api/knowledge/locations`,
`store/persistence/project_knowledge/locations.rs`) or adopting a repository
(`project_placement.rs`) no longer writes this table: both refuse a machine that has not joined
(`PersistError::MachineNotJoined`). Read by `state.machine_now`, the knowledge health report
(`project_knowledge/health.sql`), the project detail rehydrate (`rehydrate/project_detail.rs`), and
every reader that turns a machine uuid into a name.

| Column | Type | Purpose |
|---|---|---|
| `machine_uuid` | `UUID` | Primary key; the machine's durable identity |
| `name` | `TEXT NOT NULL` | The machine's display name; CHECK not blank; unique ignoring case |
| `name_source` | `TEXT NOT NULL DEFAULT 'host'` | CHECK `host` (set from the hostname at join) or `operator` (set by a rename) |
| `host_name` | `TEXT` | The hostname the machine joined with; the migration filled it from `name` |
| `sidecar_version` | `TEXT` | The sidecar's `<release>+<sha>`, read from its `proxy-forward/<version> health` User-Agent |
| `sidecar_seen_at` | `TIMESTAMPTZ` | When `/api/health` last saw that User-Agent |
| `version` | `BIGINT NOT NULL DEFAULT 0` | Rises whenever a fact other than `sidecar_seen_at` changes, so a reader can tell the machine's state moved |

**Constraints:**
- CHECK `btrim(name) <> ''` (unnamed)
- UNIQUE index `uq_projects_machines_lower_name` on `lower(name)`

**Trigger:** `machines_guard` (BEFORE UPDATE, `projects.machines_guard()`). On a row whose
`name_source` is `operator`, it puts back the old `name` and `name_source` unless the transaction
set `mike.machine_rename` to `on`, so an older build's upsert cannot write the hostname over an
operator's name. It raises `version` by one when `name`, `name_source`, `host_name` or
`sidecar_version` changed and the update did not change `version` itself.

### `projects.machine_capabilities`

Added by `20261209100001_machine_capabilities.sql` (#628). What each machine can run: one row per
machine and capability, written by that machine only. `machine_state::join` writes a
`provider:<name>` row with `ok = true` for every provider the build knows and deletes the
`provider:` rows of providers it does not; the probe pass (`crates/mike-features/src/machine_probe/`,
[`ARCHITECTURE.md`](ARCHITECTURE.md#decision-machine-state-decides-where-work-runs)) writes the
others through `PersistHandle::record_capabilities`. A machine with no `provider:` row has not yet
reported what it can run: it knows no provider, its verdicts are `Unknown`, and the settings check
does not refuse a value because of it. No row ever holds a key.

| Column | Type | Purpose |
|---|---|---|
| `machine_uuid` | `UUID NOT NULL` | FK → `projects.machines(machine_uuid)` ON DELETE CASCADE |
| `capability` | `TEXT NOT NULL` | CHECK, a closed set plus the prefix `setting:`: `provider:openrouter`, `provider:claude`, `provider:codex`, `provider:local`, `provider:agy`, `cli:claude`, `cli:codex`, `cli:agy`, `account:claude` (`20270101020250`, #1179: not ok while Claude refuses the signed-in account; a machine with no such row counts as accepted), `key:openrouter`, `key:local_llm`, `endpoint:local_llm`, `endpoint:embedder`, `endpoint:reranker`, and `setting:<key>` (migration `20261217100031`, #633): one row per checked model setting in force, `ok` whether this machine can run what the setting names, `detail` ending ` \| roles: <roles that need it>`. Read by the Wright check `setting_machine_cannot_run` |
| `ok` | `BOOLEAN NOT NULL` | Whether the last probe found it working |
| `detail` | `TEXT` | Why not, in words (`key rejected (401); read from <env var>`, `unreachable: …`); never the key |
| `checked_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Moves on every probe |
| `since` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Moves only when `ok` flips; the side-call chain rule reads it |

**Primary key:** `(machine_uuid, capability)`.

**Triggers:** `machine_capabilities_inserted` (AFTER INSERT) and `machine_capabilities_flipped`
(AFTER UPDATE when `ok` changed) raise the machine's `projects.machines.version` by one.

---

### `projects.location_instruction_files`

Added by `20261216120000_location_instruction_files.sql` (#645). One row per instruction file a
location loads, as its machine's checkout watcher (`workspace/checkout_watch.rs`,
`store/persistence/location_instructions.rs`) last read it: `CLAUDE.md`, `.claude/CLAUDE.md`,
`CLAUDE.local.md` and `AGENTS.md` at the root, `.claude/rules/**/*.md`, `.claude/agents/**/*.md` and
`.claude/skills/*/SKILL.md`. A row is written only when its file is added or its kind, hash or size
changes, and deleted when the file is gone; a gone location keeps its rows. Read by
`project_state/read.rs` into `LocationState.instruction_files` (`mike project show`).

| Column | Type | Purpose |
|---|---|---|
| `location_uuid` | `UUID NOT NULL` | FK → `projects.locations(location_uuid)` ON DELETE CASCADE |
| `rel_path` | `TEXT NOT NULL` | Path relative to the location's root |
| `kind` | `TEXT NOT NULL` | CHECK `claude_md`, `agents_md`, `rule`, `agent`, `skill` |
| `sha256` | `TEXT NOT NULL` | Hex sha256 of the contents (not indexed) |
| `bytes` | `BIGINT NOT NULL` | Size; CHECK `>= 0` |
| `seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When this version of the file was first recorded |

**Primary key:** `(location_uuid, rel_path)`.

---

### `projects.project_checks`

Added by `20261216120002_project_checks.sql` (#645). A project's check commands. The operator sets
them with `mike project checks <project> [--test CMD] [--build CMD] [--lint CMD] [--clear KIND]`; a
fleet definition's `check.test_command` is recorded as the test command with `set_by = 'fleet'`
when the operator set none (`set_project_check` never lets a fleet overwrite an operator's row).
Read by `project_state/checks.rs` into `ProjectState.checks`: fleets fill an empty
`check.test_command` from `test`, and Wright's repair check runs `build` with `{packages}`
expanded. A project merge copies the merged project's rows to the survivor, keeping the survivor's
on conflict (`project_merge.rs`).

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `kind` | `TEXT NOT NULL` | CHECK `test`, `build`, `lint` |
| `command` | `TEXT NOT NULL` | Shell command; CHECK not blank. `{packages}` stands for `-p <crate>` per crate a Wright fix touched |
| `set_by` | `TEXT NOT NULL` | CHECK `operator`, `fleet` |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Last change |

**Primary key:** `(project_id, kind)`.

---

### `projects.pair_decisions`

Added by `20270101002000_routing_evidence.sql`. What a person decided about two projects: a row per
decision, written by `POST /api/projects/{project_path}/merge` and
`POST /api/projects/{project_path}/different` (`crates/mike/src/project_pairs/decided.rs`). The newest
row of a pair counts. A pair without a row was not decided, which says nothing.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `source_project_id` / `target_project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE; CHECK two different projects |
| `decision` | `TEXT NOT NULL` | CHECK `same`, `different` |
| `mikes_answer` | `TEXT NOT NULL` | CHECK `shown`, `unknown`, `not_shown`: whether mike's answer about the pair had been given to a person before, in the list of suggestions or on the Decisions page. `unknown`: a build that kept no offers had suggested it, or it could not be read (`20270101014100`, in place of `suggested`) |
| `came_through` | `TEXT NULL` | CHECK `web_app`, `api`: whether the call came from mike's own page. Neither proves who decided. Only `web_app` becomes an example, for review |
| `facts` | `JSONB NULL` | What mike knew about both projects then: the question's facts, the numbers a fit reads and the repository family |
| `decided_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When it was decided |

**Indexes:** `idx_pair_decisions_source` and `idx_pair_decisions_target`, on `(source_project_id, id DESC)`
and `(target_project_id, id DESC)`: the foreign keys' own lookups.

---

### `projects.pair_offers` and the view `projects.pairs_shown`

Added by `20270101014100_project_pairs_shown.sql`. Every pair that `GET /api/projects/merge-suggestions` suggests is
written here before the answer goes out (`crates/mike/src/project_pairs/offers.rs`); when it cannot be written, nothing
is suggested. So a restart or another machine knows what was listed. A row shows that mike sent the pair, not that
somebody read it.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `pair_key` | `TEXT NOT NULL` | `pair:<smaller project uuid>/<larger one>`, the `item_key` of `decisions.items` at `project_merge` |
| `version` | `TEXT NOT NULL` | The question set and who answered: the model with its revision, or the rules' version and the rule. A pair seen in any version was seen |
| `attempt_id` | `UUID NULL` | The `decisions.attempts` row whose answer was sent. No foreign key: attempts are written in the background, an offer is not |
| `offered_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | The first time |

**Constraint:** `pair_offers_once`, UNIQUE NULLS NOT DISTINCT `(pair_key, version, attempt_id)`.

`pairs_shown` (`pair_key`, `shown_at`, `is_known`) adds the suggestions of builds that kept no offers, read from
`decisions.records` with `is_known` false: they may have been listed. It also has the held-back pairs that somebody asked to
see (`projects.pair_samples`). `decisions.answer_was_shown` reads the view, so a blind check is not drawn on such a pair,
and an answer given after the pair was listed does not count.

---

### `projects.pair_samples`

Added by `20270101014110_project_pairs_held_back.sql`. Every pair that mike compares and no rule settles gets a row before
mike is asked about it (`crates/mike/src/project_pairs/samples.rs`, `enter_samples.sql`). One in five is held back from the
list of suggestions, at random and whatever the answer turns out to be. The row is the proof that a blind check on the pair
belongs to a fair sample.

| Column | Type | Purpose |
|---|---|---|
| `pair_key` | `TEXT` | Primary key, as in `projects.pair_offers` |
| `entered_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When it was first compared |
| `chance` | `DOUBLE PRECISION NULL` | The chance to be held back, 0.2 for every pair. NULL: an earlier build had asked about it, so it took no part and is not held |
| `is_held` | `BOOLEAN NOT NULL` | What the draw said. It never changes |
| `held_until` | `TIMESTAMPTZ NULL` | 14 days after the draw; set exactly when `is_held` |
| `released_at` | `TIMESTAMPTZ NULL` | When somebody asked to see the held-back pairs (`include_held=true`). That ends the hold for all of them, because a pair missing from the full list gives mike's answer away as well |

`projects.pair_is_held(pair_key)` says whether a pair is kept off the list now: held, not released, no blind check on it
answered, and either before `held_until` or with a check open that can still be answered. The trigger
`trg_blind_check_random_pair` on `decisions.blind_checks` refuses `is_uniform` at `project_merge` for a pair that is not held.

---

### `projects.locations`

Added by `20260920000008_project_knowledge.sql`. A machine-qualified checkout of a logical project;
"paths do not define portable project identity" (table comment). Upserted on `(machine_uuid,
root_path)` by `store/persistence/project_knowledge/locations.rs` (`POST /api/knowledge/locations`,
`define_knowledge_project`) and `repo_adoption.rs`; `last_seen` is bumped on every re-registration
and by knowledge document writes (`project_knowledge/documents.rs`). Referenced by
`sessions.sessions.location_uuid`, `memory.knowledge_sources.location_uuid`,
`memory.lesson_file_conflicts.location_uuid` (CASCADE), `launch.fleets.location_uuid` and
`launch.runs.location_uuid` (SET NULL), and `projects.location_former_roots` (CASCADE). Read by the knowledge read/search/health
queries, `mailbox.session_real_project_id()` (a session's project from its working folder),
`change_record/checkouts_with_working_sessions.sql`, the work-thread import
(`work_threads/import.rs`, `project.rs`) and `project_merge.rs`.

| Column | Type | Purpose |
|---|---|---|
| `location_uuid` | `UUID DEFAULT gen_random_uuid()` | Primary key |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` (no ON DELETE action) |
| `machine_uuid` | `UUID NOT NULL` | FK → `projects.machines(machine_uuid)` (no ON DELETE action) |
| `root_path` | `TEXT NOT NULL` | The checkout's root on that machine; CHECK not blank |
| `last_seen` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Last registration or knowledge write that named this location |
| `origin_url` | `TEXT` | The checkout's normalized git remote, recorded by the machine that holds it (`workspace/checkouts.rs`, each knowledge scan); how a checkout on another machine finds its project. A location with one holds the paths below it also when it holds another project's location (`projects.deepest_location`, #891). NULL for a folder that is not a checkout root and for a repository without a remote |
| `parent_location_uuid` | `UUID` | FK → `projects.locations(location_uuid)` ON DELETE SET NULL. For a git worktree, the location of its main checkout on the same machine, set by `workspace/checkout_watch.rs` on each knowledge scan; NULL for a main checkout, a clone, or a folder never seen on disk (`20261118030000_location_lifecycle.sql`) |
| `gone_at` | `TIMESTAMPTZ` | When the machine's knowledge scan first found the root missing on disk; cleared when it returns or the location moves. NULL while present |
| `present_at` | `TIMESTAMPTZ` | Last time the machine's knowledge scan found the root on disk, refreshed at most every 10 minutes. NULL until first seen; an automatic move needs it |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the row was registered (rows older than the migration carry its time). An automatic move only targets a checkout registered after the missing one was last seen |
| `replacement_done_at` | `TIMESTAMPTZ` | When the owning machine last re-placed the automatic sessions under this root (`project_state/replace.rs`). NULL means a re-placement is owed; the owning machine's location refresher claims it. `20261209110000_project_state_locations.sql` stamped every existing row |
| `default_branch` | `TEXT` | The branch the checkout's `refs/remotes/origin/HEAD` names, written by `workspace/checkout_watch.rs` on each knowledge scan when it differs; NULL when the checkout has none. A gone location keeps its last value (`20261216120001_locations_default_branch.sql`, #645) |
| `repository_origins` | `TEXT[]` | For a folder that is no repository and holds two or more: the normalized remotes, sorted, of the repositories directly in it, written when a session is placed there (`project_state/folder.rs`). A repository without a remote adds nothing, so the array can be empty. The same folder on another machine is matched by them. NULL for any other location (`20261231215000_folder_of_repositories_is_a_project.sql`, #884) |

`root_path` changes in place when a checkout moves (`store/persistence/location_move.rs`, `mike project move`, `POST /api/projects/locations/move`, or the automatic move in `workspace/checkout_watch.rs`); `location_uuid` stays, and the old root goes to `projects.location_former_roots`.

**Constraints:**
- UNIQUE `(machine_uuid, root_path)`
- CHECK `btrim(root_path) <> ''` (unnamed)
- `locations_parent_not_self`: CHECK `parent_location_uuid IS DISTINCT FROM location_uuid`

**Indexes:**
- `locations_project`: `project_id` (BTree)
- `locations_origin_url`: `origin_url` (BTree, partial: not null)
- `locations_parent`: `parent_location_uuid` (BTree, partial: not null)
- `locations_machine_root_prefix`: `(machine_uuid, root_path text_pattern_ops)` (BTree) — prefix lookups of `projects.deepest_location`
- `locations_location_project_key`: UNIQUE `(location_uuid, project_id)` and `locations_location_machine_key`: UNIQUE `(location_uuid, machine_uuid)` (`20261212100000_locations_place_keys.sql`, #630) — the targets of the session place keys on `sessions.sessions`

**Project state triggers:**
- `trg_locations_rearm_replacement` — BEFORE UPDATE OF `root_path`, `machine_uuid`, `project_id`, `gone_at`; `projects.rearm_location_replacement()` sets `replacement_done_at` to NULL when the root, machine or project changes or a gone location returns.
- `trg_locations_former_root` — AFTER UPDATE OF `root_path`; `projects.record_former_root()` keeps the old root (trailing `/` trimmed) in `projects.location_former_roots` and removes the new root from that list.
- `trg_locations_origin` — AFTER INSERT OR UPDATE OF `origin_url`; `projects.record_location_origin()` adds the remote to `projects.location_origins`, without any credentials.
- `trg_locations_generation_ins` / `_del` (once per statement that inserted or deleted rows) and `trg_locations_generation_upd` (per row, when `root_path`, `project_id` or `machine_uuid` changed, or `gone_at` turned NULL or non-NULL) bump the `project_locations` row of `memory.change_generations`.

**Triggers:** `trg_locations_row_changed` (AFTER INSERT OR DELETE) and `trg_locations_row_changed_update` (AFTER UPDATE when `project_id`, `machine_uuid`, `root_path`, `origin_url`, `parent_location_uuid` or `created_at` changed, or `present_at` turned NULL or non-NULL); NOTIFY `proxy.row_changed`, table `locations`, `id` the location's machine uuid (`20261123120000`). The 10-minute `present_at` refresh, `gone_at` and `last_seen` bumps send nothing. `trg_projects_locations_row_changed` on `projects.projects` (AFTER UPDATE when `merged_into_id` or `project_uuid` changed) sends the same table with `id` `projects.projects`. Readers: the per-machine checkout memo (`store/persistence/location_memo.rs`) behind `checkout_rows`, `locations_on_machine` and `machine_location_roots`, and the change-record supervisor.

---



## Domain: `sessions`

### `sessions.sessions`

One row per Mike session UUID, preserving existing Claude Code UUIDs. Provider runtime identities are mapped
through `runtime.threads`. The session UUID lives here; all child tables reference `sessions.id`
(bigint). The `mike.session_summary_v` view re-exposes `session_uuid::text` as `session_id` for the
REST/MCP API.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_uuid` | `UUID NOT NULL UNIQUE` | Mike session UUID; existing Claude UUIDs unchanged |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `title` | `TEXT NULL` | Best-effort session title from title-sidecar request |
| `pinned` | `BOOLEAN NOT NULL DEFAULT FALSE` | Exempts from TTL eviction |
| `ttl_override` | `INTERVAL NULL` | Per-session TTL override; NULL = inherit project/global default |
| `first_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `last_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Updated on every terminal request |
| `last_status` | `TEXT NULL` | Last request status |
| `pin_created_at` | `TIMESTAMPTZ NULL` | When session was pinned |
| `ttl_override_set_at` | `TIMESTAMPTZ NULL` | When TTL override was set |
| `overview` | `TEXT NULL` | Two-paragraph narrative overview of the session, LLM-generated or operator-authored |
| `overview_generated_at` | `TIMESTAMPTZ NULL` | Timestamp the LLM generated `overview`; NULL when `overview` is unset or operator-authored |

**`overview`/`overview_generated_at` tri-state** (migration `20260702000002_add_session_overview.sql`; also
documented on `PersistHandle::set_session_overview`): `overview NOT NULL, overview_generated_at NULL` =
operator-authored (manual override); `overview NOT NULL, overview_generated_at NOT NULL` = LLM-generated at
that timestamp; both NULL = no overview yet. Distinct from the per-turn stop-response digest served by
`GET /api/sessions/{id}/overview` (`rehydrate.rs`) — that endpoint answers "what did each turn say", this
column pair answers "what happened in this session" as a whole. Neither column is indexed: a two-paragraph
free-text field has no equality/range predicate use.

**Columns absent** (now computed in `mike.session_summary_v`): `request_count`, `last_path`,
`last_models`.

**Indexes:**
- `brin_sessions_last_seen`: `last_seen` BRIN(32) — time-range session scans
- `idx_sessions_pinned`: `id WHERE pinned = TRUE` (BTree partial) — eviction sweep
- `idx_sessions_project_last_seen`: `(project_id, last_seen DESC)` (BTree) — project → session list
- `idx_sessions_title_trgm`: `title WHERE title IS NOT NULL` (GIN trgm partial) — title fuzzy search

**Trigger:** `trg_sessions_row_changed` — AFTER UPDATE; NOTIFY `proxy.row_changed`

**Trigger:** `trg_session_overviews_row_changed` — AFTER UPDATE OF `overview_generated_at` when it changed; NOTIFY `proxy.row_changed`, table `session_embedding_sources` (`20261120167510`). The session vector sweep waits for it; it does not wait on `trg_sessions_row_changed`, which also fires on status changes.

**Trigger:** `corrections_placed` — AFTER UPDATE OF `project_id` when the row leaves the `(no project)` sentinel (`20261231211400`, mike#570). `state.corrections_placed()` queues each eligible correction of the session from the last 30 days that has no evidence and no saved proposal for the lesson proposer, which had left it out while the session had no project.

---

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `location_uuid` | uuid REFERENCES projects.locations(location_uuid). Since #630 also part of the place keys below: a located session's project and machine are its location's |
| `cwd` | text. The session's working directory, from its workspace registration |
| `placement_revision` | bigint, non-null. Existing rows start at zero. New sessions and changes to project, location, resolution or machine draw a revision from `sessions.placement_revision_seq` (`20261231210302`). Admission and cache readers compare revisions for the same session UUID. |
| `project_resolution` | text NOT NULL DEFAULT `'unresolved'` (`20260722000000_project_identity_from_session_cwd.sql`); CHECK `IN ('unresolved', 'git', 'operator', 'location')` since `20261209110004_sessions_location_resolution.sql`. `location`: placed automatically at `location_uuid` (`project_state::place`). `git`: a scratchpad session that took its parent's project with no location. `operator`: only ever an operator's own assignment, `location_uuid` NULL, never re-placed. `unresolved`: the `(no project)` sentinel. `20261219100006` rewrote every `operator` row that carried a location (an older binary's automatic bind) to `location` |
| `machine_uuid` | uuid. Machine (`projects.machines`) the session was sighted on: written when the row is created (`session_tree::admit`, the host machine of the mike that admits it) and filled on an older row that has none; backfilled from `location_uuid`'s machine by migrations `20261118020000_session_machine.sql` and `20261212100002_sessions_machine_backfill.sql`, retagged by `merge_machine_identity`. FK `sessions_machine_fkey` since #630 (below). Read by `GET /api/sessions` (`machine` field and filter), `GET /api/sessions/{id}`, the workspace roster and `sessions.session_places`. Unindexed: the filter runs over a table of thousands of rows. |

**The session tree (#630, `20261212100000`–`20261212100011`).** A session hangs off a machine, and a
located session off its location, whose project and machine it shares:

| Constraint | Definition |
|---|---|
| `sessions_machine_fkey` | `machine_uuid` → `projects.machines(machine_uuid)`, `DEFERRABLE INITIALLY DEFERRED`: a binary older than #630 deletes a merged legacy machine before it retags that machine's sessions |
| `sessions_location_project_fkey` | `(location_uuid, project_id)` → `projects.locations(location_uuid, project_id)`, deferred, no cascade. A writer that changes a location's project moves its sessions and their copies in the same transaction (`project_merge::move_project_rows`, `project_state::place::move_session`) |
| `sessions_location_machine_fkey` | `(location_uuid, machine_uuid)` → `projects.locations(location_uuid, machine_uuid)`, `ON UPDATE CASCADE`, deferred: a location moved to another machine carries its sessions' machine |
| `sessions_located_has_machine` | CHECK `location_uuid IS NULL OR machine_uuid IS NOT NULL` |

Each was added `NOT VALID` and validated by its own migration, which first repairs what would break it:
`…07` clears machines `projects.machines` does not hold; `…08` unlocates a session whose machine differs
from its location's (it keeps its project, so placement can find it a location on its own machine); `…09`
raises an exception naming the first ten ids when a located session's project differs from its location's,
because only `move_session` can move its copies; `…10` gives located rows without a machine their
location's.

A located session's machine is written by its writer: `move_session` gives the session its new
location's machine (`session_tree::place::take_location_machine`) before it writes the location. The
fill trigger `sessions_fill_machine_from_location` that `…01` added for binaries older than #630 was
dropped with its function by `20261220100000_drop_sessions_fill_machine_trigger.sql` (#665); a located
row written with no machine now fails `sessions_located_has_machine`.

**Placement index rollout (#783).** Migration `20261231210300` builds the recent-session index concurrently. Migration `20261231210301` extends the change notifications and `20261231210302` adds revision ordering. Migration `20261231210303` checks the index before the migration run can succeed. For every database in the rollout, run the following read-only check and retain its result alongside the migration ledger.

```sql
BEGIN READ ONLY;
SET LOCAL search_path = pg_catalog;
SET LOCAL statement_timeout = '5s';
SET LOCAL lock_timeout = '2s';
SELECT indisvalid, indisready, indislive, pg_get_indexdef(indexrelid) AS definition
FROM pg_index
WHERE indexrelid = to_regclass('sessions.idx_sessions_machine_recent')
  AND indrelid = 'sessions.sessions'::regclass;
COMMIT;
```

Expect one row with all three flags true and exactly
`CREATE INDEX idx_sessions_machine_recent ON sessions.sessions USING btree (machine_uuid, last_seen DESC, id)`.
A missing row or different definition requires investigation. Leave an unexpected object untouched.
An interrupted build can leave a matching invalid index that `IF NOT EXISTS` skips.
After confirming the definition and checking `pg_stat_progress_create_index` for active work on this table,
the rollout owner can run `REINDEX INDEX CONCURRENTLY sessions.idx_sessions_machine_recent` outside a
transaction for the matching invalid index. Repeat the check and resume normal migrations. Leave the
ledger intact. `scripts/test-placement-index` exercises interruption, retry and recovery on `mike-test-pg`.

**Rows are created in one place.** `session_tree::admit::admit` (`store/persistence/session_tree/admit.rs`)
is the only `INSERT INTO sessions.sessions` (`crates/mike/tests/tree_guard.rs` holds this).

**Session state columns (#626, `20261213100001`, validated by `20261213100002`).** The session's own
facts, all nullable with no default. Who writes each and how readers use them:
[`ARCHITECTURE.md` §18c](ARCHITECTURE.md#18c-session-state).

| Column | Type | Definition |
|---|---|---|
| `kind` | `TEXT NULL` | CHECK `sessions_kind_check`: `interactive`, `print`, `ask_kit`, `fleet_seat`, `template`, `workflow`, `subagent`, `wright_engineer`, `codex`, `agy`, `stage`, `unknown` (`stage` since `20261230100000`) |
| `kind_rule` | `TEXT NULL` | CHECK `sessions_kind_rule_check`: `launch_seat`, `wright`, `codex`, `ask_kit_cwd`, `stage_cwd`, `entrypoint_sdk`, `path`, `probe`, `jev_probe`, `probe_rejected`, `lane`, `legacy_class`, `launch_plain`, `entrypoint_cli`, `flow`, `none`. Changed only when `sessions.kind_rule_supersedes(new, stored)`, or by the hourly sweep when a person kept typing in a session filed as a test (`probe_rejected`) |
| `launcher` | `TEXT NULL` | Who started the session (`20261231211300`, #695). CHECK `sessions_launcher_check`: `person`, `mike_spawn`, `mike_fleet`, `temet_herdr`, `temet_work`, `ask_kit`, `mike_job`, `other_program`; NULL when nothing says |
| `launcher_rule` | `TEXT NULL` | CHECK `sessions_launcher_rule_check`: `header`, `launch`, `wright`, `ask_kit_cwd`, `temet_cwd`, `prompt`, `entrypoint_sdk`, `entrypoint_cli`, `none`. Changed only when `sessions.launcher_rule_supersedes(new, stored)` |
| `launched_for` | `JSONB NULL` | What the session was started for: an object (CHECK `sessions_launched_for_check`) with any of `issue`, `step`, `stage`, `role`, `purpose`, `run_id`, `seat`, `launch_id`, `asker`, `kit`, `ask`, `job`, `program`; NULL when nothing is known |
| `seat_role` | `TEXT NULL` | CHECK `sessions_seat_role_check`: `plain`, `template`, `fork`; set for launched sessions |
| `client`, `client_version` | `TEXT NULL` | The client (for example `claude_code`) and its version: first sight, then the session's main-lane requests, Codex observations (`copy_runtime_session_facts`), and Remote Control, which fills `client_version` only when it is NULL (`fill_client_version`) |
| `permission_mode` | `TEXT NULL` | From the sighting, the launch's `--permission-mode`, or `dontAsk` for a Wright investigation |
| `model` | `TEXT NULL` | The model of the newest main-lane request |
| `context_window` | `INTEGER NULL` | Reported by a client (Codex); NULL for Claude Code sessions |
| `request_facts_at` | `TIMESTAMPTZ NULL` | Capture time of the main-lane request that last wrote `client`, `client_version` and `model`; an older request writes none of them |
| `parent_session_id` | `BIGINT NULL` | FK `sessions_parent_session_id_fkey` → `sessions.sessions(id)` ON DELETE SET NULL |
| `parent_via` | `TEXT NULL` | How the session continues its parent, as its client reported at start: `resume`, `fork` or `clear` (`sessions_parent_via_check`). Added by `20261218100000_sessions_parent_via.sql` (#631), check validated in `20261218100001` |
| `last_heartbeat_at` | `TIMESTAMPTZ NULL` | Set by registration, `renew_workspace_lease` and Remote Control's `renew_lease_on_heartbeat.sql` |
| `ended_at` | `TIMESTAMPTZ NULL` | When the session ended, at or after its last activity; read through `sessions.session_lifecycle`, which also counts later activity |
| `ended_reason` | `TEXT NULL` | CHECK `sessions_ended_reason_check`: `released`, `reaped_dead_pid`, `lease_lapsed`, `lapsed`, `killed`, `launch_closed`, `budget_released`, `runtime_ended` ([`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md#how-a-session-ends) lists the writer of each) |

The CHECKs and the foreign key were added `NOT VALID` with a 2-second lock timeout and validated in the
next migration, which does not block writers. Indexes: `sessions_parent_session_idx` on
`parent_session_id WHERE parent_session_id IS NOT NULL`, and `sessions_kind_pending_idx`
(`20261213100005`) on `id WHERE kind IS NULL OR kind_rule = 'none'`, the hourly sweep's kind candidates, and
`sessions_launcher_pending_idx` (`20261231211300`) on `id WHERE launcher IS NULL`, its launcher candidates.
Migration `20261213100011` copied the Codex facts of the existing `runtime.session_facts` rows onto their
session rows (client, version, model and window through `coalesce(new, stored)`, kind `codex` where none,
`runtime_ended` for a terminal lifecycle the view did not already read as ended).

**Session state functions (`20261213100003`).** Each has a Rust mirror in `crates/mike-base/src/session_state/`
and a parity test.

| Function | Returns |
|---|---|
| `sessions.kind_rule_rank(rule text) → integer` | IMMUTABLE. 13 for `launch_seat` down to 1 for `none`; `ask_kit_cwd` and `stage_cwd` share 10; the three probe rules share 7; `codex` and `flow` share 2, so any rule that says who uses a session outranks its runtime; NULL for an unknown rule |
| `sessions.kind_rule_supersedes(new text, old text) → boolean` | IMMUTABLE. True when `old` is NULL, `new` ranks higher, or `old` is `probe` or `jev_probe` and `new = 'probe_rejected'` |
| `sessions.is_driven_by_a_program(launcher text, cwd text) → boolean` | IMMUTABLE (migration `20261231234500`, #1088). True for the launchers `mike_job`, `ask_kit` and `other_program`, and for a scratch folder that Claude Code makes for itself. The second judge draws no decision of such a session, and `decisions.labels` leaves out its labels of the points that read the operator's words |
| `sessions.a_program_drives(session_id bigint) → boolean` | STABLE. The same for a stored session; false for NULL or an unknown id. `decisions.labels` and the second judge's sample read it |
| `sessions.launcher_rule_rank(rule text) → integer` | IMMUTABLE (`20261231211300`). 9 for `header` down to 1 for `none`; NULL for an unknown rule |
| `sessions.launcher_rule_supersedes(new text, old text) → boolean` | IMMUTABLE. True when `old` is NULL or `new` ranks higher |
| `sessions.session_class_of(kind text) → text` | IMMUTABLE. The old `memory.turn_facts.session_class` code: `interactive`, `stage`, `unknown` → `operator`; `print`, `ask_kit`, `wright_engineer`, `codex`, `agy` → `synthetic`; the other four to themselves; NULL → NULL |
| `sessions.lifecycle(last_seen, last_heartbeat_at, ended_at, lease_renewed_at, released_at) → text` | STABLE. `ended` when the later of the two ends is at or after the latest activity (or there is an end and no activity); `active` with a request in the last 15 minutes; `open` with a heartbeat or lease renewal in the last 15 minutes; `idle` otherwise |
| `sessions.effective_end(…same five…) → timestamptz` | STABLE. The later of the two ends when the lifecycle is `ended`, else NULL |

### `sessions.session_places` (view)

Added by `20261212100011_session_places.sql` (#630). The one reader of a session's place: one row per
session, `session_id`, `session_uuid`, `machine_uuid`, `machine_name`, `location_uuid`, `root_path`,
`project_id`, `project_uuid`, `project_resolution`. Joins `projects.projects` and left-joins
`projects.locations` and `projects.machines`. Read by `PersistHandle::session_place(SessionRef)` and
`session_places(&[i64])` (`session_tree/place.rs`).

### `sessions.session_lifecycle` (view)

Added by `20261213100004_session_lifecycle_view.sql` (#626). The one reader of whether a session is
running and how it ended: one row per session, `session_id`, `lifecycle` (`active`, `open`, `idle`,
`ended`), `ended_at`, `ended_reason`, `last_active_at` (the latest of `last_seen`, `last_heartbeat_at` and
the lease renewal). It left-joins `workspace.session_registrations` on `session_id`, because binaries from
before #626 write only the registration: their release (`released_at`) ends the session, and their
re-registration or lease renewal counts as activity through `lease_renewed_at`, the later of
`registered_at` and `lease_expires_at - interval '15 minutes'`. When the session's own `ended_at` is at or
after its last activity, the view shows that end and its `ended_reason`, so a later release does not
replace it; otherwise the end is the release and the reason reads `released`. Both columns are NULL
while the session is not ended. Read by the roster (`fetch_session_liveness`), mail recipients
(`resolve_recipients.sql`), condition presence (`presence.sql`), the fleet correlation nodes, the
gone-launch closure, the end writers' guard (`end_guarded`, `reap_end.sql`, `record_launch_closed.sql`,
`record_fleet_launch_closure.sql`), the lapse sweep and the Wright `stale_launches` check (rewritten onto
the view by `20261213100010`).

### `sessions.session_goals`

Added in migration `20260629000003_session_goals.sql` (`next_steps` column added in
`20260629000005_session_goals_next_steps.sql`). One goal per session, set by the steering subsystem or MCP
(`set_session_goal`). 1:1 extension of `sessions.sessions` — the PK is the FK, so resolving a session's goal
is a single indexed PK lookup; no separate unique index is needed.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT PRIMARY KEY` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `goal` | `TEXT NOT NULL` | Goal text |
| `set_by` | `TEXT NOT NULL DEFAULT 'mcp'` | Origin of the goal write |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `next_steps` | `TEXT NOT NULL DEFAULT ''` | Free-text next-steps note alongside the goal |
| `role` | `TEXT NULL` | Free-text role the session declares for itself (e.g. `rust-developer`, `coordinator`); open set, no enum. `GET /api/fleet/graph` resolves a node's role from this column first, falling back to `agents.agents.name` only when the session is a dispatched subagent |
| `display_name` | `TEXT NULL` | Free-text handle the session declares for itself (e.g. `observer-1`, `rust-dev-alpha`); open set, **not unique**. What peers see instead of a uuid prefix, and what mailbox `name:` addressing resolves against |
| `instructions` | `TEXT NULL` | The standing brief this session was given — distinct from `goal` (the current objective under that brief) and `next_steps` (what it will do next) |
| `goal_source` | `TEXT NULL` | Who last wrote `goal` (`mcp`, a registration path, `side-call`, …). Added in `20261117050000_side_calls.sql`. The side-call roster worker writes `goal` only while it is empty or `goal_source = 'side-call'`; NULL on older rows counts as the session's own |

Added in migration `20260713140000_session_goals_role.sql`. `role` is declared, never inferred from goal/title
text — a goal paragraph is not a role. Free-text because `agent_dispatches.subagent_type` already spans 20+
definitions and a spawned peer session (coordinator, reviewer, observer, …) has no dispatch row at all, so it
must declare its own role through this column.

`display_name` and `instructions` added in migration
`20260920000001_session_identity_name_instructions.sql`, which turns this row into the session's full
declared **identity**: name, role, instructions, goal, next_steps. Identity extends this row rather than
growing a second 1:1 table because `role` — the field `role:` mailbox fan-out already resolves against —
was here first; splitting name off would have meant two writes and a join for one concept.

`display_name` carries **no uniqueness constraint**, deliberately. Two live sessions may declare the same
name, and `resolve_name_recipient` reports `Ambiguous` with the candidate uuids rather than letting a
constraint violation surface at write time — the same shape session-id-prefix resolution already uses. Both
name and role resolution match case-insensitively, served by the partial functional indexes below.

`instructions` is fenced as DATA wherever a peer's row is rendered (roster, briefing, fleet graph). It is the
most instruction-shaped text in any of those payloads and is still only a report of what someone else was
told.

**Indexes:**
- `idx_session_goals_display_name_lower`: `lower(display_name) WHERE display_name IS NOT NULL` (BTree partial functional) — mailbox `name:` resolution
- `idx_session_goals_role_lower`: `lower(role) WHERE role IS NOT NULL` (BTree partial functional) — `role:` fan-out (`resolve_role_recipients`), which matches case-insensitively as of the same migration

### `sessions.session_analyzer_overrides`

Added in migration `20260712000001_session_analyzer_overrides.sql`. Backs `PATCH
/api/sessions/{id}/analyzers/{name}` (issue temet-ai/mike-private#174): a per-session enable/disable override for one
analyzer (a category analyzer or `weasel_intercept`), overlaid on top of
`AnalyzerRegistry::snapshot()`'s global state by `GET /api/sessions/{id}/analyzers`. Many-per-session
(one row per overridden analyzer), unlike the 1:1 `session_goals` shape — mirrors `steering.enrolments`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `analyzer_name` | `TEXT NOT NULL` | Stable analyzer identifier (e.g. `overselling_analyzer`, `weasel_intercept`) |
| `enabled` | `BOOL NOT NULL` | Per-session override value |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `uq_session_analyzer_overrides_session_analyzer` (UNIQUE): `(session_id, analyzer_name)` — also
  serves the "all overrides for this session" lookup via its leftmost column, so no separate
  `session_id`-only index is needed.

### `sessions.client_stages`

Added in migration `20261204100000_session_client_stages.sql` (temet-ai/mike#611). Which injection
stages a session's client (tether) serves itself, as the client declared them. Keyed on the session
UUID with no foreign key, because tether declares at session start, before mike has captured a
request. Written by `client_stages::declare_from_client` (spawned, after the in-memory set is
updated) and read once at startup (`run_client_stages_reload`, last 7 days).

| Column | Type | Purpose |
|---|---|---|
| `session_uuid` | `UUID PRIMARY KEY` | The Claude Code session id |
| `stages` | `TEXT[] NOT NULL` | Stage names (`self_identity`, `workspace_briefing`, `change_record_tail`, `reminders`, `git_read_hint`, `memory_keeper`, `recall`, `weasel_guard`); a new declaration adds to the set |
| `declared_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | First declaration |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Last declaration that added a stage |

**Indexes:**
- `idx_client_stages_updated_at`: `(updated_at DESC)` — the startup reload's window

### `requests.injected_blocks`

Added in migration `20261204110000_injected_blocks.sql` (temet-ai/mike#613). Every source-tagged
`<system-reminder source="...">` block in a forwarded main-lane request, raw or escaped as Claude Code
writes hook output, with the sender that placed it. Written from a spawned task by
`pipeline::held::Pending::bind` (`crates/mike-features/src/pipeline/held.rs`) once the request row
has its id; read back for one session
by `latest_held_blocks` (through `load_held_blocks`, before the stages run and in `/context`) when a
session's thread root is not in memory after a restart, and by
the Wright check `injection_repeats` (migration `20261204110001`; since `20261231227100` it leaves out a lesson or
thread card that came again more than ten prompts after it was last delivered, which #737 allows). Every request id column holds a
`requests.requests.id` (temet-ai/mike#642; migration `20261205061200` deleted the rows written
before, which held the proxy's process counter). No foreign keys: the retention sweep deletes
request rows on its own schedule.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `session_uuid` | `UUID NOT NULL` | The Claude Code session id |
| `request_id` | `BIGINT NOT NULL` | The `requests.requests.id` of the request that carried the block |
| `root_request_id` | `BIGINT NOT NULL` | The thread root's `requests.requests.id`: the session's first request or the latest create request; `0` when the root was not known yet |
| `source` | `TEXT NOT NULL` | The block's `source` attribute |
| `content_sha256` | `TEXT NOT NULL` | SHA-256 of the block's trimmed inner text, unescaped |
| `carrier` | `TEXT NOT NULL` | `proxy`, `client`, `context` (earlier messages of a create request) or `missed` (held by the previous root, not replayed by a re-create) |
| `repeat_of_request_id` | `BIGINT NULL` | For a repeat, the `requests.requests.id` that first carried the same block under the same root; for `missed`, the request that first carried it |
| `seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_injected_blocks_session_root`: `(session_uuid, root_request_id)` — the restore read
- `idx_injected_blocks_repeats`: `(seen_at DESC) WHERE repeat_of_request_id IS NOT NULL` — the Wright check
- `idx_injected_blocks_seen_at`: `(seen_at)` — the boot load's held blocks of sessions seen in 24 h
  (migration `20261208090005`, built concurrently; temet-ai/mike#632)

---

## Domain: `state`

Added by temet-ai/mike#632, one table per migration (`20261208090000` to `20261208090004`). Facts that
mike or a session's stages decide from and that used to live only in process memory: a restart reads
them back. Every part reads them through one handle (`crates/mike-base/src/state_store/`) and writes
them through one `StateWriter` per process, which saves dirty keys every 250 ms. `mike_adhoc` reads
the schema through `pg_read_all_data`. #633's views and #634's action record come in later migrations.

temet-ai/mike#629 (`20261211100000` to `20261211100015`, one table or view per migration) adds a running
mike's live facts to `state.boots`, the worker records (`state.workers`, `state.worker_hours`,
`state.worker_boot_runs`), dependency conditions (`state.dependencies`), the session toggle freezes
(`state.session_toggle_freezes`) and the views `state.settings_in_force`, `state.session_job_roles`, `state.worker_roles`,
`state.openrouter_credit`, `state.machine_links` and `state.mike_now`. What reads them and why:
[`ARCHITECTURE.md`](ARCHITECTURE.md#decision-mike-state-records-what-each-running-mike-has-loaded-runs-and-depends-on).

### `state.boots`

One row per `mike serve` boot, written by `serve/state_boot.rs::record_boot` before the listener binds
(never by a smoke run). The writer sets `stopped_at` and `unsaved_at_stop` at shutdown.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `machine_uuid` | `UUID NOT NULL REFERENCES projects.machines` | The machine (`machine_state::join` wrote its row before the boot) |
| `instance_id` | `TEXT` | `config.instance_id` |
| `boot_generation` | `UUID NOT NULL UNIQUE` | `/api/health`'s `instance.boot_generation` |
| `build_version`, `build_sha` | `TEXT` | The package version and `/api/health`'s `build.sha` |
| `started_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `migration_version` | `BIGINT` | The newest migration the binary embeds |
| `db_tier` | `TEXT NOT NULL` | `shared` or `local_fallback` |
| `open_links` | `JSONB NOT NULL DEFAULT '[]'` | LLM links the boot load found open: `{link, open_until, cooldown_ms}` |
| `boot_load_ms` | `INTEGER` | How long the boot load took (capped at 5 s) |
| `stopped_at` | `TIMESTAMPTZ` | Set by the writer's shutdown flush |
| `unsaved_at_stop` | `INTEGER` | Dirty keys the shutdown flush could not save |
| `heartbeat_at` | `TIMESTAMPTZ` | The machine's one heartbeat (`20261209100002_state_boots_heartbeat.sql`, #628): the running process sets it to `now()` once before its workers start and then every 60 s (`machine_state/heartbeat.rs`). NULL on a boot of a build older than #628, and on a smoke run |
| `known_roles` | `TEXT[]` | The worker roles this build knows (`worker_roles::names()`). NULL on a boot of a build older than #629 (`20261211100000_state_boots_live.sql`, like every column below) |
| `expected_workers` | `TEXT[]` | Every worker this build spawns on this machine: `serve::worker_specs::WORKERS`, one `scheduled_job:<job>` per scheduled job, and the parts' jobs |
| `settings_version` | `BIGINT` | The `settings_in_force` generation this process has loaded |
| `settings_loaded_at` | `TIMESTAMPTZ` | When it loaded it |
| `restart_pending` | `TEXT[]` | Restart-only setting keys whose configured value differs from the one this process started with |
| `listener` | `TEXT` | CHECK in (`connecting`, `connected`, `backing_off`): the config listener |
| `listener_since` | `TIMESTAMPTZ` | When `listener` last changed |
| `last_notice_at` | `TIMESTAMPTZ` | The listener's last notification, written at most once a minute |
| `feed` | `TEXT` | CHECK in (`alive`, `stopped`): the change-feed pump |
| `feed_since` | `TIMESTAMPTZ` | When `feed` last changed |
| `build_committed_at` | `TIMESTAMPTZ` | The build's HEAD commit time (`BuildStamp::committed_at`, `20261225100000_state_boots_build_committed_at.sql`, #687): the rank `state.machine_build` orders builds by. NULL (unranked) for a dirty tree, a `dev-build`, `mbx-build` or `unknown` identity, and a boot of a build older than #687 |

`mike_state::boot_live::run` writes the #629 columns when one of them changes, starting when
`set_current_boot` names the boot, so facts seen before the row existed are written then.

**Indexes:** `idx_state_boots_machine_started`: `(machine_uuid, started_at DESC)`.

### `state.machine_beat` (view)

Added by `20261209100003_state_machine_beat.sql` (#628). The heartbeat rule, written once: one row
per machine that has a boot, for its newest boot (by `started_at`, then `id`). Reads `state.boots`
only.

| Column | Purpose |
|---|---|
| `machine_uuid`, `boot_id`, `started_at`, `heartbeat_at`, `build_sha`, `build_version` | The newest boot |
| `beating` | `heartbeat_at` is under 180 s old |
| `stale` | `heartbeat_at` is set and 180 s old or more: the machine beat and stopped |
| `build_committed_at` | The newest boot's build commit time (`20261225100001_state_machine_beat_build_committed_at.sql`, #687) |

A boot with no heartbeat (an older build) is neither beating nor stale. Readers:
`PersistHandle::machines_yielding` (the `stale` machines, in the lease gate's yielding list),
`state.machine_build`, `latest_boot_id_for`, `state.machine_now`, the conditions list
(`conditions/sql/machines.sql`) and Wright's live-run reconcile
(`wright/sql/engineer/live_runs.sql`).

### `state.machine_build` (view)

Added by `20261225100002_state_machine_build.sql` (#687). The build rule, written once: one row per
`state.machine_beat` row. The newest build is the ranked build (non-NULL `build_committed_at`) with
the latest commit time among beating machines. Builds are ranked by commit time, not boot time, so a
restarted or rolled-back old binary does not count as newer.

| Column | Purpose |
|---|---|
| `machine_uuid`, `build_sha`, `build_committed_at` | The machine's newest boot |
| `newest_build_sha` | The newest build's sha; NULL while no ranked build beats |
| `behind` | A ranked build beats and this machine's build is unranked or has an older commit time |

Readers: `PersistHandle::machines_yielding` (a behind machine holds no worker role, and others take
its leases) and `state.machine_now`.

### `state.machine_now` (view)

Added by `20261209100007_state_machine_now.sql` (#628), redefined heartbeat-only by
`20261222100002_state_machine_now_heartbeat_only.sql` (#671). Every machine as it is now. Read through
`PersistHandle::machines_now`, `machine_now` and `machine_by_name_or_uuid`
(`machine_state/machines_now.sql`, ordered by `lower(name)`) by `mike machine list|show|wait`, the
lease gate's side-call chain rule and the settings write check.

| Column | Purpose |
|---|---|
| `machine_uuid`, `name`, `name_source`, `host_name`, `version` | From `projects.machines` |
| `boot_id`, `build_sha`, `build_version`, `started_at`, `heartbeat_at` | The newest boot, from `state.machine_beat` |
| `heartbeat_age_secs` | Seconds since `heartbeat_at` |
| `up`, `up_basis` | `up` is `up_basis <> 'down'`; the basis is described below |
| `caps_known` | The machine has a `provider:` capability row (it runs #628 or later) |
| `capabilities` | JSONB object, capability → `{ok, detail, checked_at, since}`; `{}` when none |
| `roles` | The `llm.worker_leases` roles it holds, sorted |
| `sidecar_version`, `sidecar_seen_at` | From `projects.machines` |
| `sidecar_up` | `sidecar_seen_at` is under 120 s old |
| `build_committed_at` | The newest boot's build commit time, from `state.machine_beat` |
| `behind`, `newest_build_sha` | From `state.machine_build` (`20261225100003_state_machine_now_behind.sql`, #687); `behind` is false for a machine with no boot |

**The up rule.** A machine is up only on its heartbeat: while the newest boot's heartbeat is under
180 s old (`up_basis` `heartbeat`), and `down` otherwise, a boot with no heartbeat included. The
view reads `projects.machines`, `projects.machine_capabilities`, `state.machine_beat`,
`state.machine_build` and `llm.worker_leases` (for `roles`) and nothing else
(`20261222100002_state_machine_now_heartbeat_only.sql`, #671).

### `state.llm_links`

Per machine and link: the LLM link stores (steering health, role outages with `announced`, the
claude CLI usage-limit gate, the refused Claude account, provider timeout backoff, the decision breaker, side-call link breakers
and their fallback window, the reranker breaker). Primary key `(machine_uuid, link)`; `link` is
`steering`, `claude_cli`, `claude_account` (`20270101020250`, #1179), `decisions`, `rerank`, `side_call_fallback`, `role:<role>`, `provider:<name>`
or `side_call:<model>`. Columns: `failures`, `failing_since`, `announced`, `open_until`, `cooldown_ms`,
`hold_until`, `hold_wait_ms`, `timeout_streak`, `recent_calls TIMESTAMPTZ[]`, `last_failure JSONB`,
`updated_at`. Loaded whole for this machine at boot (`llm/link_state.rs::restore`).
A provider timeout records its latest time as the only entry in `recent_calls`, retaining
`failing_since` for the start of the streak. After one probe period of failure, lease admission
blocks the affected provider until two probe periods have elapsed since its last timeout.
Older rows without a last timeout use the start of the streak. The next successful call clears it.
The `claude_account` row exists only while Claude refuses the account this machine is signed in with
(HTTP 401, 402 or 403). `failing_since` is the first refusal, `hold_until` the time of the next check,
`announced` whether the operator's notice was given, and `last_failure` holds `status`, `message` and
`account` (the organisation and address `claude auth status` names). The machine probe's check deletes
the row when Claude answers it, or answers it with a usage limit.

### `state.llm_limiter_windows`

The call limiter's windows. Primary key `(machine_uuid, limiter, "window", role)`, `limiter` in
(`global`, `decisions`), `window` in (`rate`, `ceiling`); columns `used`, `window_start`, `updated_at`.

### `state.session_memos`

What mike gave, held back or decided for a session. Primary key `(session_uuid, kind, subkey)`, no
foreign key (a memo can come before the session row; the retention worker deletes the memos of swept
sessions and rows expired more than an hour ago).

| Column | Type | Purpose |
|---|---|---|
| `session_uuid` | `UUID NOT NULL` | |
| `kind` | `TEXT NOT NULL` | `lesson_score`, `steer_debounce`, `verdict_deferred`, `roster_delivered`, `notices_seen`, `agent_lessons_client`, `agent_lessons_proxy`, `wake`, `filter_replay`, `client_take` (#631's), `lesson_decided`, `side_call_backoff` (#634, `20261216063404`), `lesson_choice` (#705, `20261231212403`: the rule that chose a lesson and its situation score, and since #736 its probability of use, fan and calibration), `supply_hold` (#737, `20261231227000`: the session's prompt count, the prompt at which each lesson and thread card was last supplied, and since #1053 whether a lesson's line was copied from the session this one was forked from or added by the proxy, and whether that history was read), `codex_context` (#1066, `20261231231100`: the text mike gave a Codex session with one prompt, and the ids of its lessons) |
| `subkey` | `TEXT NOT NULL` | Per kind: lesson id, `<steerer_id>:<topic>`, item id, agent type, source kind, take id, `<context_id>:<lesson_id>` (`lesson_decided`), `roster` (`side_call_backoff`), `last_asked` (`notices_seen`: what had been seen before the last continuation that held a notice), the id of the prompt's item (`codex_context`), or `''` (`supply_hold` among others) |
| `value` | `JSONB NOT NULL` | |
| `expires_at` | `TIMESTAMPTZ` | `wake` 5 min after the wake, `filter_replay` 1 h after last use, `verdict_deferred` the live item's lookback end (historical progress has no timer expiry) |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:** `idx_state_session_memos_kind_updated` `(kind, updated_at)`;
`idx_state_session_memos_expires` `(expires_at) WHERE expires_at IS NOT NULL`. The prime reads by the
primary key's leading `session_uuid`.

`verdict_deferred` keeps one judgment ledger per supplied item: `until`, `failures`,
`last_error`, `fingerprint`, `rubric`, `source_revision`, `purpose`, `outcome` and a claim token.
Legacy timestamp-only values remain readable. Claims and their completion use awaited transactions.
Successful unsure results wait for changed input validity; transport failures use bounded backoff.
The source-version projection is `memory.supply_judgment_inputs` (`20261231210004`).

### `state.knowledge_work`

Migration `20261231210200_knowledge_work.sql` creates one row per machine catalog,
location catalog, checkout inspection or managed source. Owner UUIDs reference
the existing machine, location and source records. `pending` and `processed` bound
the unacknowledged inputs. The server boot, expiry and increasing fence identify
the executor. `due_at` orders ready work, retry and expiry recovery. `verified_at`
records successful inspection. `specification` stores selection and provenance.
The source row's `collector` distinguishes external, builtin and declaration
ownership. Only a scanner fingerprint matching the current generation identifies
an existing source as scanner-owned during migration. Other rows default to
external ownership. Retired declarations keep their work row to reject late
collector writes.
`checkout_cache` holds instruction stamps and hashes. The byte, file and update
counters accumulate across successful completions.

### `memory.knowledge_file_state`

One JSON inventory per managed source, keyed by relative file path. Each entry
holds a metadata stamp, content hash and inclusion flag. Document bodies stay in
`memory.knowledge_revisions`. The work row's `indexed_generation` determines
whether a collector may reuse the inventory.

### `state.project_work`

Migration `20261231210700_project_work.sql` (mike#799). One row per project and purpose: who is
consolidating the project's lessons, when it is due and what came of it. Written by the
`lesson_consolidation` worker (`mike-lessons/src/store/persistence/project_work/`) and closed by
`project_merge.rs`. Read by `GET /api/projects/{project}/state`. The lessons that wait are in
`state.project_lessons_waiting`. See [`SCOPED_WORK.md`](SCOPED_WORK.md#project-lesson-consolidation).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `purpose` | `TEXT NOT NULL` | `raw_to_daily`, `daily_to_long_term` or, since `20261231211100`, `memory_review` |
| `due_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | The project is not claimed before this time |
| `attempts` | `INT NOT NULL DEFAULT 0` | Database failures in a row |
| `waits` | `INT NOT NULL DEFAULT 0` | Passes in a row that ended because the embedder gave no usable answer |
| `refused` | `JSONB NOT NULL DEFAULT '[]'` | `[{lesson_id, revision, attempts, retry_at, error}]`. `retry_at` is null once the lesson is held, after eight attempts |
| `unanswered` | `JSONB NOT NULL DEFAULT '[]'` | `[{lesson_id, tried_at, error}]`. Asked after all others, the one tried longest ago first |
| `last_error`, `last_result`, `last_completed_at` | `TEXT`, `TEXT`, `TIMESTAMPTZ` | The last pass. `last_error` is null after a pass that completed |
| `machine_uuid`, `boot_id` | `UUID`, `BIGINT` | The holder while claimed. FK → `projects.machines`, `state.boots`, both ON DELETE SET NULL |
| `fence` | `BIGINT NOT NULL DEFAULT 0` | Raised by every claim and by a merge; a result with an older fence is dropped |
| `expires_at` | `TIMESTAMPTZ` | End of the claim, five minutes after it was taken |
| `closed_at`, `closed_reason` | `TIMESTAMPTZ`, `TEXT` | Set together when the project was merged |
| `read_judged_at`, `read_item_id` | `TIMESTAMPTZ`, `BIGINT` | The position of a `memory_review`: the last verdict it has read (`20261231211100`). Both set or neither |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:** unique `(project_id, purpose)`; `project_work_machine` and `project_work_boot`, partial,
for the foreign keys.

### `state.project_lessons_waiting` (view)

Each lesson that waits for a step: `purpose`, `project_id`, `lesson_id`, `revision`, `since`,
`refused_until` (`infinity` while held) and `tried_at`. For `raw_to_daily` that is a raw lesson
without an embedding, neither a fleet's `carry` candidate nor a `worked_example`, with no open shape finding. For
`daily_to_long_term` it is a daily lesson other than a worked example, with `since` the time of its embedding. Lessons of a merged
project are left out. The claim, its next due time, the pass and the project state all read this view.

### `state.session_work`

The first scoped queue (`20261231210001`) owns one row per session, actor instance and purpose.
It references the session, input/checkpoint turns, executing machine and boot with real foreign keys.
Pending and processed generations, due time, retry state, attempts and claim fence survive executor
replacement. Partial due/expiry indexes select active work; inactive session history does not create
one task per session. Roster completion and its protected session-goal update share one transaction.
See [Scoped work](SCOPED_WORK.md) for ownership and extension boundaries.

`20261231212601_session_work_without_guard_label.sql` is the last to replace the functions that fill the
queue: `state.turn_changed`, `state.facts_changed`, `state.session_label_input`, `state.queue_session_input`
and `state.finish_session_input`, with the views `state.session_work_standing` and `state.actor_work`.
Rows with `actor_kind = 'turn_guard_label'` are history: nothing queues that job, and the migration closed
its open rows as `retired`. Label work comes only from `reply_label`.

`last_result` is the result of the last finished input. For the turn judge and the session judge it can
also be `session_quiet` or `session_kind`: the row was settled as `waiting` with its inputs unfinished,
because the claim leaves it out. See [Work the judges leave out](SCOPED_WORK.md#work-the-judges-leave-out).

### `state.judged_kind(kind)` (function)

`20261231210900`, IMMUTABLE. True for the kinds of session the two judges act on: `interactive`, `stage`
and `unknown`, with null read as `unknown`. `state.queue_session_input` writes no judge work for another kind.

### `state.session_inputs`

The inputs of a work row (`20261231210100`), one per event and source. `20261231210600` added how an
input waits. See [Waiting without asking again](SCOPED_WORK.md#waiting-without-asking-again).

| Column | Type | Purpose |
|---|---|---|
| `answers` | `JSONB` | Model answers of earlier attempts by request fingerprint; null once the input fails or ends |
| `refused_by` | `TEXT` | The resource and the limit of the last refusal, such as `claude: rate_limit` |
| `refusals` | `INTEGER NOT NULL` | Attempts that had to wait because a resource refused |

### `state.actor_checkpoints`

What one actor has concluded about one session, or a project review about its project's lessons
(`20261231211100`), one row per accepted version (`20261231210800`). Rows are only added. See
[Continuing actor threads](SCOPED_WORK.md#continuing-actor-threads) and
[Project lesson review](SCOPED_WORK.md#project-lesson-review). Project reviews are the only writer: rows
with a `work_id` are the saved assessments of a removed steerer, kept as history.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT` | Identity primary key |
| `work_id` | `BIGINT` | References `state.session_work(id)` with `ON DELETE CASCADE`; unique with `version` |
| `project_work_id` | `BIGINT` | References `state.project_work(id)` with `ON DELETE CASCADE`; unique with `version`. Exactly one of this and `work_id` is set, and a project row leaves `input_id`, `turn_id`, the `through` columns and `conversation` null |
| `version` | `INTEGER NOT NULL` | 1 and up; a save names the version it continues from |
| `input_id` | `BIGINT` | References `state.session_inputs(id)` with `ON DELETE SET NULL`; unique where `input_done` |
| `input_done` | `BOOLEAN NOT NULL` | True when accepted with the input's result, false for a portion read on the way |
| `turn_id` | `BIGINT` | The turn last judged; references `memory.operator_turns(id)` with `ON DELETE SET NULL` |
| `through_request_id`, `through_ord` | `BIGINT`, `INTEGER` | The last tool call read. Set for every session row |
| `through_ask_id` | `BIGINT` | The newest entry of the ask ledger taken into account |
| `fence` | `BIGINT NOT NULL` | The claim that saved it |
| `rubric`, `model` | `TEXT NOT NULL` | The question set with a hash of the prompt, and the model that answered last |
| `conversation` | `JSONB` | The provider conversation a session row was continued from; history, null on project rows |
| `read_calls` | `BIGINT[] NOT NULL` | `tools.uses` ids this version read, or `memory.supplied_items` ids for a project review, at most 500 |
| `body` | `JSONB NOT NULL` | The assessment |
| `created_at` | `TIMESTAMPTZ NOT NULL` | When |

### `state.project_review_questions`

What a review of a project's lessons could not settle (`20261231211100`, mike#800). Open while
`closed_reason` is null.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT` | Identity primary key |
| `project_work_id` | `BIGINT NOT NULL` | The project's review, `state.project_work(id)`; cascades |
| `source_work_id` | `BIGINT` | The review it was opened in, when that project was merged into this one; cascades |
| `lesson_id`, `lesson_revision` | `BIGINT NOT NULL`, `INTEGER NOT NULL` | The lesson asked about; `memory.lessons(id)`, cascades. Moves to the new text when the lesson is reworded |
| `question`, `waits_for` | `TEXT NOT NULL` | At most 220 and 100 characters |
| `evidence` | `BIGINT[] NOT NULL` | At most 10 supplied item ids |
| `opened_by`, `last_shown_by`, `closed_by` | `BIGINT` | `state.actor_checkpoints(id)`, `ON DELETE SET NULL` |
| `closed_reason`, `closed_evidence` | `TEXT`, `BIGINT[] NOT NULL` | The answer and the verdicts that settled it, or that the lesson is no longer in use |
| `created_at` | `TIMESTAMPTZ NOT NULL` | When it was opened |

### `state.project_review_carries`

The last review of a merged project that the survivor's review has to read (`20261231211100`):
`checkpoint_id` (primary key), `project_work_id` (the survivor) and `accepted_by`, the review that
read it, null until then. All three reference with `ON DELETE CASCADE`.

### `state.project_review_exceptions`

Verdicts of a merged project on the wrong side of the survivor's position (`20261231211100`):
`project_work_id`, `supplied_item_id` (primary key together, both cascade), `judged_at` and `unread`.
`unread` true is a verdict behind the position that still has to be read, false one ahead of it that
the merged project had read. A row applies while the verdict keeps that `judged_at`.

### `state.project_verdicts_waiting` (view)

Each verdict on a lesson that a project's review has still to read: `project_id`,
`supplied_item_id`, `judged_at` (when the receipt became available), `lesson_id`, `session_id`, `verdict`
and `rationale` (said from the receipt). It holds only what `decisions.independent_supply_verdicts` has:
no model's verdict and no check by hand (`20270101010200`, #1126, #718). The claim,
the review and the project state read this view. A project
without a review row counts as having read up to 90 days ago.

### `state.session_resource_pause`

A resource nobody may use until `until_at` (`20261231210100`): a provider, a provider and role,
`session/<id>`, or `allowance/lesson_proposer`. `cause` (`20261231210600`) names the limit that set it.

### `state.allowance_claims`

One row for each claim under a shared allowance (`20261231210600`). Rows are only added.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT` | Identity primary key |
| `resource` | `TEXT NOT NULL` | `allowance/lesson_proposer`; indexed with `claimed_at` |
| `input_id` | `BIGINT NOT NULL` | References `state.session_inputs(id)` with `ON DELETE CASCADE`; indexed |
| `claimed_at` | `TIMESTAMPTZ NOT NULL` | When |
| `outcome` | `TEXT NOT NULL` | `started` (with a call), `evidence_only` (needs none) or `used_up` (found none left) |
| `until_at` | `TIMESTAMPTZ` | The end of the pause; set only for `used_up` |

### `state.session_work_failures`

One row for each change of a `state.session_work` row to `failed` (`20261231210304`), written by the
trigger `trg_session_work_failed`, so it covers every statement that makes the change. New evidence
reopens the work row and clears its reason; this table keeps the count, time and reason.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT` | Identity primary key |
| `work_id` | `BIGINT NOT NULL` | References `state.session_work(id)` with `ON DELETE CASCADE`; indexed |
| `generation` | `BIGINT NOT NULL` | The claimed input generation that failed |
| `attempts` | `INTEGER NOT NULL` | Attempts used when it failed |
| `retry_reason` | `TEXT NOT NULL` | Why; a refusal by a shared limit starts with `shared_refusal:` and is never expected here |
| `failed_at` | `TIMESTAMPTZ NOT NULL` | When; indexed |

### `llm.call_admissions`

Consumed attempts (`20261231210003`) record attempt identity, limiter scope, provider, actor,
subject session, executor and eventual call receipt. The attempt is committed before external I/O.
An unreceipted attempt still consumes its normal rolling-window capacity. `llm.call_attempts`
combines admissions and older/unlinked call records without counting a receipted attempt twice.
Session admission excludes explicitly uncounted history/evaluation actors. Existing spend and
credit policies remain separate from the hard shared call-count windows.

### `state.worker_memos`

A lease-held worker's progress cursor, shared across machines so the next lease holder carries on.
Primary key `(worker, key)`; `worker` in (`supply_verdict`); columns `value JSONB`, `updated_at`. Today
one row: `('supply_verdict', 'standing_covered')`.

### `state.workers`

One record per worker loop per machine (`20261211100001_state_workers.sql`, #629), written by
`worker_state::WorkerRecord`. Primary key `(machine_uuid, worker)`; `machine_uuid` references
`projects.machines` with `ON DELETE CASCADE`. `boot_id` has no foreign key, so a record outlives the
pruning of the boot that wrote it.

| Column | Type | Purpose |
|---|---|---|
| `worker` | `TEXT NOT NULL` | The `WorkerSpec` name; a scheduled job is `scheduled_job:<job>` |
| `role` | `TEXT` | The leased role (`worker_roles::names`) the worker runs, or NULL |
| `boot_id` | `BIGINT` | The boot that last wrote the row |
| `cadence_kind` | `TEXT NOT NULL` | CHECK in (`every`, `window`, `window_once`, `event`) |
| `cadence_secs` | `INTEGER` | The period of `every`; 86400 for window cadences; the backstop or NULL for `event` |
| `record_interval_secs` | `INTEGER NOT NULL` | CHECK `>= 60`: the worker's tick, at least 60 s. A record not written within twice this is not alive (`state.worker_roles`) |
| `lease_timeout_secs` | `INTEGER` | The lease timeout for the worker's tick, when it has a role |
| `last_started_at`, `last_finished_at` | `TIMESTAMPTZ` | |
| `last_outcome` | `TEXT` | CHECK in (`started`, `ran`, `ran_empty`, `skipped`, `declined`, `failed`, `waiting`) |
| `last_skip` | `TEXT` | The `Skip` reason of the last skip or decline (`toggle_off`, `disabled_setting`, `lease_held_elsewhere`, `cannot_serve`, `quiet_window`, `idle`, `no_client`, `no_checkout` and the rest of `worker_state::Skip`) |
| `last_due` | `TEXT` | CHECK in (`scheduled`, `window_pass`, `window_once`, `catch_up`, `manual`, `first_ever`): why the last run was due |
| `last_window_start` | `TIMESTAMPTZ` | The window of the last window run |
| `last_trigger` | `TEXT` | `schedule` or `manual` |
| `quiet_until` | `TIMESTAMPTZ` | Until when the worker is quiet on purpose (outside its window) |
| `last_error` | `TEXT` | The last failure's message |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `skip_detail` | `TEXT` | The words of the check behind `last_skip`, when the machine cannot do the work; cleared with `last_skip` (`20261231210501`, like the next two) |
| `last_result` | `JSONB` | What the last pass did, from a worker that reports it: `reason`, `counts`, `useful`, `error` |
| `last_useful_at` | `TIMESTAMPTZ` | When a pass last stored something; an upsert keeps the later value |

Routine writes go through the state writer when the outcome, skip reason or result reason changes, otherwise every
half `record_interval_secs` capped at 60 s (every 30 s for the 60 s minimum interval); each write
stamps `updated_at` with the time it
was made, and a delayed batch cannot move it backwards. A finish of a worker whose cadence is an hour or more, or a window cadence, is its own
statement (`PersistHandle::finish_worker`). Read by `state.worker_roles`, `GET /api/learning-loop`,
`GET /api/scheduled-jobs` and `mike doctor`'s expected-worker check (`state/expected.rs`).

### `state.worker_hours`

Per machine, worker and hour (`20261211100002_state_worker_hours.sql`): `runs`, `empty_runs`, `skips`,
`failures` (`INTEGER NOT NULL DEFAULT 0`). Primary key `(machine_uuid, worker, hour)`. Counts are
kept in memory and added once a minute when they changed (`worker_state::hours::run_flusher`), which
also deletes this machine's rows older than 30 days once an hour.

### `state.worker_boot_runs`

Each worker's first finished run in each boot (`20261211100003_state_worker_boot_runs.sql`), so a run
that a restart repeated can be seen. Primary key `(machine_uuid, worker, boot_id)`; no foreign key on
`boot_id`. Inserted by the awaited finish statement (`ON CONFLICT DO NOTHING`), so only workers with
an awaited finish have rows.

| Column | Type | Purpose |
|---|---|---|
| `first_run_at` | `TIMESTAMPTZ NOT NULL` | When the boot's first finished run started (its finish time when the record saw no start) |
| `first_finished_at` | `TIMESTAMPTZ` | When that run finished |
| `first_due`, `first_window_start` | `TEXT`, `TIMESTAMPTZ` | Why it was due, and its window |
| `last_finished_before`, `last_window_before` | `TIMESTAMPTZ` | What the record held when the boot started |
| `seeded` | `BOOLEAN NOT NULL DEFAULT false` | `last_finished_before` came from older run evidence (the spec's seed) on the first boot that kept records |

Rows older than 30 days are deleted by the machine that wrote them, with `state.worker_hours`.

### `state.dependencies`

One condition per machine, dependency and scope (`20261211100004_state_dependencies.sql`). Primary key
`(machine_uuid, dependency, scope)`; `machine_uuid` references `projects.machines` with `ON DELETE
CASCADE`.

| Column | Type | Purpose |
|---|---|---|
| `dependency` | `TEXT NOT NULL` | CHECK in (`database`, `database_load`, `openrouter_credit`) |
| `scope` | `TEXT NOT NULL DEFAULT ''` | For `openrouter_credit`, the key scope: the first 16 hex characters of the key's sha256, never the key |
| `condition` | `TEXT NOT NULL` | `database`: `answering`, `down`. `database_load`: `ok`, `high`. `openrouter_credit`: `answering`, `out_of_credit` |
| `since` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Moves only when the condition changes |
| `detail` | `JSONB NOT NULL DEFAULT '{}'` | `database`: `tier` (`shared` or `local_fallback`) and the reason, or on recovery the down period; `database_load`: `db_secs_per_hour` and the report detail, of the latest report that has a window |
| `affects_sessions` | `BOOLEAN NOT NULL` | True for `database` and `openrouter_credit`, false for `database_load` |
| `checked_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Moves on every observation |

### `state.session_toggle_freezes`

The feature toggles a session got at its first request (`20261211100005_state_session_toggle_freezes.sql`),
recorded once: `insert_toggle_freeze` uses `ON CONFLICT (session_uuid) DO NOTHING`, so the first
insert wins.

| Column | Type | Purpose |
|---|---|---|
| `session_uuid` | `UUID PRIMARY KEY` | No foreign key: the insert runs before capture has written the session |
| `machine_uuid` | `UUID NOT NULL` | The machine that froze it; no foreign key |
| `boot_id` | `BIGINT` | The boot that froze it |
| `version` | `BIGINT` | The settings version in force at the freeze |
| `toggles` | `JSONB NOT NULL` | The eight session toggles and the session-scoped setting rows (`feature_rows`), `feature_toggles::freeze::FrozenToggles` |
| `frozen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:** `idx_session_toggle_freezes_machine_frozen` `(machine_uuid, frozen_at)`, for the boot load of
this machine's last 30 days. The retention sweep deletes rows older than 30 days.

### `state.settings_in_force` (view)

`20261211100011_state_settings_in_force_view.sql`. Every setting and toggle as each machine has it
configured: one row per machine (from `projects.machines` and `config.machine_settings`) and key.

| Column | Purpose |
|---|---|
| `machine_uuid`, `kind` | `kind` is `setting` or `toggle` |
| `key`, `value` | A toggle's value is its `enabled` as JSON |
| `source` | `machine` (a `config.machine_settings` row, which wins) or `shared` |
| `changed_at`, `changed_via`, `changed_by`, `build_sha` | From the newest `config.change_log` row for the subject (`<key>@<machine>` for a machine row) |

Keys with no row read their compiled default and are not listed; whether a key applies live or on
restart is added by the reader from `SETTINGS_META`. Read by `mike print-config` and by
`state.mike_now` (the spend ceiling).

### `state.worker_roles` (view)

`20261211100012_state_worker_roles_view.sql`, last rewritten by `20270101020260` (#1182). One row per
`llm.worker_leases` row, plus one per role that some up machine knows and nobody leases. A role with a
worker in `state.session_job_roles` that the newest boot of an up machine expects gets one row judged
by those workers instead, with or without a lease row: `holder_machine` and `heartbeat_at` are NULL,
`lease_fresh` is false, and `worker` is the worker that decided the status. Columns: `role`, `holder_machine`, `heartbeat_at`,
`heartbeat_age_secs`, `lease_fresh` (the heartbeat is within the holder record's
`lease_timeout_secs`, or 180 s with no record), `status`, `worker`, `last_skip`, `quiet_until`,
`skip_detail`, `last_result` and `last_useful_at` (the newest over all machines). `status` is the first
match of `retired`, `holder_down`, `build_predates_state`, `stopped`, `off`, `quiet_on_schedule`,
`lease_expired`, `quota_wait`, `not_admitted`, `running`; a role with no lease reads `off`,
`quiet_on_schedule`, `quota_wait`, `not_admitted` or `held_by_nobody`; a role run by session jobs reads
`stopped`, `not_admitted`, `quota_wait`, `running`, `quiet_on_schedule` or `off`. The rules are
in [`ARCHITECTURE.md`](ARCHITECTURE.md#decision-mike-state-records-what-each-running-mike-has-loaded-runs-and-depends-on).

### `state.session_job_roles` (view)

`20270101020260_session_job_roles.sql` (#1182). A fixed list, `worker` and `role`: the `session_job:`
workers whose role no lease holds. `session_job:steering_intake` and `session_job:fleet_steerer`, both
`steerer`. It repeats the `session_job:` entries of `worker_specs::WORKERS` that have a role; a
database test compares the two.

### `state.session_work_standing` (view)

`20261231210503`. One row per open `state.session_work` row, by the input its claim would look at
first: `work_id`, `session_id`, `actor`, `actor_instance`, `input_id`, `standing` (`ready`, `running`,
`refused`, `waiting`, `scheduled`, `left_out`, `off`, `failed`), `held_by` (the reason), `ready_since`
(the later of its due time and the start of the oldest boot that can take it), `changed_at`,
`attempts`, `updated_at`. It repeats the rules of `claim_input.sql` and `roster_claim.sql`. The session
judge's allowance is read for the model and rubric of the newest attempt. Since `20261231210600` a
correction that needs a call reads `refused`, `daily_allowance` while the proposer's allowance is paused.

### `state.actor_progress(p_from, p_to)` (function)

`20261231210503`, STABLE. One row per actor that finished work or called a model in `[p_from, p_to)`:
`completed`, `useful`, `last_useful_at`, `p50_secs`, `p95_secs`, `p99_secs` (change to result, without
superseded, skipped and, since `20261231210600`, turnless inputs), `calls`, `refused_calls`, `repeated_calls`, `cost_usd`,
`calls_without_price`, `cost_per_useful_usd` and `detail` (the points asked at). A call made for a
piece of session work counts under that work's actor. A repeated call is a successful one that asks
again what was answered in the period: in `decisions.records` each after the first for one point,
session, judged item, question set, state and questions; elsewhere each after the third for one actor,
session, model and request. The roster's figures are each session's last refresh.

### `state.actor_work` (view)

`20261231210503`. One row per actor with queued work, for `supply_verdict` and its history, for project
knowledge by purpose, and for any other actor that repeats its calls: the count of each standing,
`oldest_ready_secs`, `oldest_held_secs`, `most_attempts`, the last 24 hours of `state.actor_progress`
and `problems`. The limits behind `problems` are in the view. Read through
`PersistHandle::read_actor_work`.

### `state.openrouter_credit` (view)

`20261211100013_state_openrouter_credit_view.sql`. Per key scope, the newest `openrouter_credit` row
from any machine (by `checked_at`): `scope`, `observed_by`, `observed`, `since`, `checked_at` and
`condition`, which is `out_of_credit` only while that newest row says so and is under 15 minutes
old, and `unknown` after.

### `state.machine_links` (view)

`20261211100014_state_machine_links_view.sql`, last rewritten by `20270101020250` (#1179). One condition per machine and LLM link, listed when
the machine has a `state.llm_links` row for it or a capability the link needs. First match wins:
`logged_out`, `account_refused`, `no_key` or `unreachable` (a needed `projects.machine_capabilities`
row is not ok; the links `provider:claude`, `claude_cli` and `claude_account` need both `cli:claude`
and `account:claude`, and a signed-out CLI is named first),
`out_of_credit` (`provider:openrouter`, when its scope is out of credit), `usage_limited`,
`breaker_open`, `backing_off`, `answering` (no failures), `unknown`. `decisions` is the link to mike's
own decision model: it needs no capability, and its condition comes
from the breaker in front of the model. It stays `breaker_open` until the model answers again, also
between the breaker's probes. Also carries `failed_capability`,
`capability_detail` and the link's `failures`, `failing_since`, `open_until`, `hold_until`,
`timeout_streak`, `updated_at`.

### `state.mike_now` (view)

`20261211100015_state_mike_now_view.sql`. One row per machine with a boot, for its newest boot. Read
through `PersistHandle::read_mike_now` (`store/persistence/state/mike_now.sql`) by the
`mike_state` cache, `mike doctor`, `mike print-config` and `mike migrate-check`.

| Column | Purpose |
|---|---|
| `machine_uuid`, `name`, `up`, `up_basis` | From `state.machine_now` |
| `boot_id`, `boot_generation`, `build_version`, `build_sha`, `started_at`, `stopped_at`, `heartbeat_at`, `db_tier` | The newest boot |
| `binary_migration_max` | The boot's `migration_version` |
| `ledger_max`, `ledger_ahead` | The newest successful `_sqlx_migrations` version, and whether it is above the binary's |
| `settings_version`, `settings_loaded_at`, `generation_now`, `settings_behind` | The loaded version against the current `settings_in_force` generation |
| `restart_pending`, `listener`, `listener_since`, `last_notice_at`, `feed`, `feed_since`, `known_roles`, `expected_workers` | From the boot row |
| `role_counts` | JSONB, status → number of roles this machine holds |
| `links` | JSONB array of `state.machine_links` rows |
| `dependencies` | JSONB array of `state.dependencies` rows; an `openrouter_credit` row also carries `effective`, from `state.openrouter_credit` |
| `limiter_windows` | JSONB array of `state.llm_limiter_windows` rows |
| `spend_today`, `spend_today_usd` | Today's (UTC) `llm.daily_spend` per role and in total, for the whole database (it has no machine) |
| `spend_ceiling_usd` | `llm.daily_spend_ceiling_usd` as configured for the machine, NULL when the default applies |

`ledger_ahead` and `settings_behind` are NULL for a boot of a build that does not record the fact.

### `state.session_context_reports`

Added by `20261213100006_state_session_context_reports.sql` (#626). A client's report that a session's
context was compacted or cleared, stored once. Written by `PersistHandle::record_context_start`
(`store/persistence/session_state/contexts.rs`) with `ON CONFLICT (session_id, event_id) DO NOTHING`, so
a resent report changes nothing. tether reports for Claude Code sessions, and the proxy for Codex ones.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `event_id` | `UUID NOT NULL` | The client's id for the event, kept across retries; unique with `session_id` (`session_context_reports_event_key`) |
| `cause` | `TEXT NOT NULL` | CHECK `compacted`, `cleared` |
| `at` | `TIMESTAMPTZ NOT NULL` | The client's time of the event |
| `reporter` | `TEXT NOT NULL` | CHECK `tether`, `proxy` (#1066, `20261231231200`: the proxy saw that a Codex history no longer holds a prompt it gave lessons with) |
| `received_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

### `state.session_turn_ends`

Added by `20261231232000_session_turn_ends.sql` (#1082). The newest turn end tether reported for a session,
one row a session. Written by `PersistHandle::record_turn_end`
(`store/persistence/session_state/turn_ends.rs`); an older or repeated report changes nothing. Its trigger
sends `proxy.row_changed` with table `session_turn_ends`.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT` | Primary key; FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `ended_at` | `TIMESTAMPTZ NOT NULL` | When the turn ended by the client's clock; compared only with the times of its requests |
| `outcome` | `TEXT NULL` | How it ended: `answer`, `aborted`, `refusal` or `error` |
| `duration_ms` | `BIGINT NULL` | How long the turn ran; tells its answer from the one before it |
| `reported_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When mike learned of it, by the database's clock; what a waiting condition is compared with |

**View `state.turn_ends`** (`session_id`, `known_at`, `answered`): every turn end mike knows, once each:
`reported_at` of a reported end, and `closed_at` for a turn that was not reported or whose main thread ran on
for more than 2 s after the last report. `answered` is false while the reported turn's answer is not stored
yet, for at most 10 s. Read by the `session_turn_ended` and `words` conditions. Give it one session's id as a
value or through a lateral join: a plain join reads every turn in the database.

### `state.session_contexts`

Added by `20261213100007_state_session_contexts.sql` (#626). One row per context of a session: the first
one, each compaction, each clear. Written by `session_state::first_sight::apply` inside `admit` (the
`first` row), and by `record_proxy_compaction` and `record_context_start`, both under the advisory lock
`hashtextextended('state.session_contexts', session_id)` and both ending in the reconcile that matches
client reports to proxy sightings (`session_state::contexts::assign`). Created empty.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `began_at` | `TIMESTAMPTZ NOT NULL` | When the context began: `first_seen` for `first`; for a proxy sighting `proxy_began_at`, or the earlier of the matched report's time and `sighted_at`; for an unmatched report its time |
| `cause` | `TEXT NOT NULL` | CHECK `first`, `compacted`, `cleared` |
| `summary_sha256` | `BYTEA NULL` | SHA-256 of the compaction summary the proxy saw; compared within one session's rows under the lock, not indexed |
| `root_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request that opened with the summary |
| `proxy_began_at` | `TIMESTAMPTZ NULL` | Completion of the session's last main-lane request before `root_request_id`, else `first_seen` |
| `sighted_at` | `TIMESTAMPTZ NULL` | When the held stage first saw the request with the summary |
| `report_id` | `BIGINT NULL` | FK → `state.session_context_reports(id)` ON DELETE SET NULL; the report that confirms this row |
| `client_reported_at` | `TIMESTAMPTZ NULL` | That report's `at` |
| `reported_by` | `TEXT NOT NULL` | CHECK `proxy`, `tether`, `first_sight`: who wrote the row first |

**Indexes:** `session_contexts_report_key` UNIQUE on `report_id WHERE report_id IS NOT NULL`;
`session_contexts_session_began_idx` on `(session_id, began_at DESC, id DESC)`;
`session_contexts_root_request_idx` on `root_request_id WHERE root_request_id IS NOT NULL`.

**Function:** `state.current_context(p_session_id bigint) RETURNS SETOF state.session_contexts`, STABLE,
`ROWS 1`: the row that began last, the higher id on a tie. Read by `PersistHandle::current_context` and
`current_context_of`, and by `record_lessons.sql`, `record_topics.sql` and `record_lesson_holdings`. A
session with no row reads as one context.

---

## Domain: `runtime`

The identity foundation was added by `20261013130000_runtime_identity_events.sql`.
The `20261112130000`–`20261112130500` migrations add bounded common observations,
diagnostic retention and mail notification state. Common views serve roster, fleet status
and session summary without synthesizing Claude request rows. See
[`RUNTIME_CONTRACT.md`](RUNTIME_CONTRACT.md) for the remaining reader audit and
[`CODEX_CAPTURE.md`](CODEX_CAPTURE.md) for quota and expiry policy.

### `runtime.storage_accounting`

One row per storage class (`facts`, `diagnostics`), holding retained rows and logical bytes.
Admission locks this row inside the write transaction. Accounting triggers include updates,
deletions and cascades; these are logical limits, not a physical Postgres disk-size promise.

### `runtime.session_facts`

One row per session, cascading on session deletion. Stores runtime, source provenance,
independently ordered lifecycle/control/model/usage facts and nullable token counts.
No prompt, tool input, tool output or response text is retained.

It stays the runtime's record of what it observed, written by `observation_write::apply` through
`upsert_session.sql`. The facts every client has (client, version, model, context window, a terminal
lifecycle) also live on `sessions.sessions`: migration `20261213100011` copied the existing rows there,
and `apply` copies them in the observation's own transaction (`copy_runtime_session_facts`,
`follow_runtime_lifecycle`), never clearing a value the session row holds.

### `runtime.observation_receipts`

Primary key `(session_id, observation_id)`. A fingerprint detects conflicting retries;
the receipt and its facts commit atomically. Receipts expire after one day and have an
expiry index. Replayed expired observations cannot recreate expired history.

### `runtime.model_calls`

Unique `(session_id, call_id)`. Stores source, requested/observed model, status,
duration, HTTP status and nullable usage. Session/time and expiry indexes support readers
and cleanup. Common views adapt existing Claude requests without copying their payloads.

### `runtime.session_items`

Unique `(session_id, item_id)`. Stores item/turn identity, kind/name, status, outcome and
provenance. Pagination uses immutable `(first_seen_at DESC, id DESC)`; updates change
`observed_at`. Content availability is explicitly `not_collected`.

### `runtime.notification_targets`

One verified local home/thread target per session, with a verification timestamp.
Targets count against the facts budget and expire; they do not contain mail bodies.

### `runtime.session_identities`

One row per quota-admitted runtime session, reserving 64 KiB for its host identity and
registration. Session creation and reservation are atomic; deletion refunds the reservation.
Namespace and thread metadata are separately charged and size-bounded.

### `runtime.project_identities`

One row per runtime-created project, reserving 16 KiB. The reservation survives deletion of
its last session, so orphaned projects cannot bypass the global facts budget. Project
deletion cascades to this row and refunds it.

### `runtime.namespaces`

| Column | Definition / purpose |
|---|---|
| `id` | UUID primary key; durable across runtime process restarts, non-nil |
| `runtime_kind` | TEXT NOT NULL; `claude` or `codex` |
| `durable_key` | TEXT NOT NULL; nonempty stable provider scope, never a PID |
| `identity` | JSONB NOT NULL; full validated `RuntimeNamespace` |
| `created_at` | TIMESTAMPTZ NOT NULL DEFAULT NOW() |

Unique `(runtime_kind, durable_key)`. Identical retries are unchanged; conflicting IDs or scopes
are rejected. Existing Claude sessions do not need a namespace backfill.

### `runtime.threads`

`trg_runtime_threads_row_changed` (`20261120166900_runtime_threads_row_changed.sql`) publishes `{table: "runtime_threads", id: provider_thread_id, session_id, op}` on `proxy.row_changed` for each new row. The mail outbox worker waits for it while no Codex thread is bound: the outbox carries only mail to or from a Codex session, and a binding is written once per Codex thread.

| Column | Definition / purpose |
|---|---|
| `session_id` | BIGINT PRIMARY KEY; FK to `sessions.sessions(id)`, ON DELETE CASCADE |
| `namespace_id` | UUID NOT NULL; FK to `runtime.namespaces(id)` |
| `provider_thread_id` | TEXT NOT NULL; opaque, nonempty and case-preserving |
| `provider_session_id` | TEXT NULL; deliberately nonunique across parent and child threads |
| `owning_seat_id` | BIGINT NULL; FK to `sessions.sessions(id)`, ON DELETE SET NULL |
| `native_parent_namespace_id`, `native_parent_thread_id` | Nullable namespace UUID FK and opaque thread TEXT pair; both present or both absent |
| `fork_namespace_id`, `fork_thread_id` | Independent nullable namespace UUID FK and opaque thread TEXT pair |
| `identity` | JSONB NOT NULL; full binding with public Mike UUIDs and original ancestry |
| `created_at` | TIMESTAMPTZ NOT NULL DEFAULT NOW() |

Unique `(namespace_id, provider_thread_id)`. Parent/fork references do not require a thread row,
so child-first ingestion retains unresolved ancestry. The namespaces themselves must exist.
Separate partial indexes cover owning-seat, native-parent and fork references. Bindings are
immutable through the runtime persistence API; a changed retry fails. The binding document
retains historical ownership when deletion clears the resolved `owning_seat_id` FK.

### `runtime.events`

| Column | Definition / purpose |
|---|---|
| `id` | BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY; stable observation ordering |
| `namespace_id` | UUID NOT NULL; FK to `runtime.namespaces(id)` |
| `ingestion_id` | UUID NOT NULL, non-nil; durable raw-ingestion retry identity |
| `provider_thread_id` | TEXT NULL; no binding FK, so evidence may arrive first |
| `envelope` | JSON NOT NULL; version, identity, source/fidelity/completeness, timestamps and unknown metadata |
| `raw_payload` | BYTEA NOT NULL; original bytes, including malformed or non-UTF-8 payloads |
| `parsed_payload` | JSON NULL; secondary parsed projection; SQL NULL differs from JSON `null` |
| `created_at` | TIMESTAMPTZ NOT NULL DEFAULT NOW() |

Unique `(namespace_id, ingestion_id)` is the replay key. An identical retry returns unchanged;
changed bytes or any changed envelope/projection field produce a conflict without overwriting
the original. Provider item/event IDs are never raw-event uniqueness keys. The envelope carries
optional provider session/thread/turn/item/event IDs, source cursor and provider timestamp,
plus receive time, positive envelope version and source/runtime/adapter version metadata.
Unknown source/envelope properties and future positive versions retain their values.

`JSON` permits escaped NULs in unknown metadata/projections that `JSONB` would reject. Original
bytes remain authoritative; parsed JSON cannot preserve whitespace or duplicate keys. Index
`idx_runtime_events_thread_order` covers `(namespace_id, provider_thread_id, id)`. Runtime event
retention/reconciliation and normalized fleet-reader projections are not implemented here.

### `runtime.codex_intake_state`

Added by `20261014070000_codex_projection_receipts.sql` (C02b), together with the six
`runtime.codex_*` tables below and unique index `idx_runtime_events_namespace_id` on
`runtime.events (namespace_id, id)`, which lets those tables reference an event together with its
namespace. The seven tables store trusted Codex receipts and the item projection built from them,
one projection generation at a time, so a new projector version can rebuild beside the active one
and replace it. They are scaffolding with no production callers: written and read only through
`crates/mike-runtime/src/store/persistence/runtime/codex/` (`intake.rs`, `generation.rs`, `apply.rs`,
`effects.rs`, `state.rs`, `projection_reads.rs`), whose only callers are
`crates/mike-runtime/src/runtime/codex/` and the tests under `tests/integration/runtime_codex/`; no proxy
path, worker, REST route or MCP tool reaches them.

This table holds one row per namespace: the last capture sequence handed out for that namespace's
receipts (`intake.rs`).

| Column | Type | Purpose |
|---|---|---|
| `namespace_id` | `UUID` | Primary key; FK → `runtime.namespaces(id)` (no ON DELETE action) |
| `last_capture_sequence` | `BIGINT NOT NULL DEFAULT 0` | Last capture sequence issued; CHECK `>= 0` |

---

### `runtime.codex_receipt_context`

The transport context of one captured Codex event (one row per `runtime.events` row admitted as a
receipt). `capture_sequence` is the projection order within the namespace. Scaffolding, no
production callers (see `runtime.codex_intake_state`).

| Column | Type | Purpose |
|---|---|---|
| `event_id` | `BIGINT` | Primary key; with `namespace_id`, FK → `runtime.events(namespace_id, id)` |
| `namespace_id` | `UUID NOT NULL` | |
| `capture_sequence` | `BIGINT NOT NULL` | Projection order within the namespace; CHECK `> 0` |
| `context_version` | `INTEGER NOT NULL` | CHECK `> 0` |
| `connection_epoch` | `UUID NOT NULL` | One app-server connection; CHECK non-nil |
| `frame_ordinal` | `BIGINT NOT NULL` | Position within the connection; CHECK `>= 0` |
| `transport_gap` | `BOOLEAN NOT NULL` | Frames may be missing before this one |
| `context_document` | `JSON NOT NULL` | The full receipt context |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- FK `(namespace_id, event_id)` → `runtime.events(namespace_id, id)` (no ON DELETE action)
- UNIQUE `(namespace_id, capture_sequence)`
- UNIQUE `(namespace_id, connection_epoch, frame_ordinal)`
- UNIQUE `(namespace_id, event_id, capture_sequence)` (the composite FK target for the application and effect tables)

---

### `runtime.codex_projection_generations`

One projection generation: a projector version's pass over a namespace's receipts. A generation is
`building` until activated, then `active`, `retired` or `failed`. Scaffolding, no production callers
(see `runtime.codex_intake_state`).

| Column | Type | Purpose |
|---|---|---|
| `generation_id` | `UUID` | Primary key; CHECK non-nil |
| `namespace_id` | `UUID NOT NULL` | FK → `runtime.namespaces(id)` (no ON DELETE action) |
| `projector_version` | `INTEGER NOT NULL` | CHECK `> 0` |
| `state_codec_version` | `INTEGER NOT NULL` | CHECK `> 0` |
| `state` | `TEXT NOT NULL` | CHECK `IN ('building', 'active', 'retired', 'failed')` |
| `last_applied_capture_sequence` | `BIGINT NOT NULL DEFAULT 0` | CHECK `>= 0` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `activated_at` | `TIMESTAMPTZ NULL` | NULL until active |

**Constraints:**
- UNIQUE `(namespace_id, generation_id)` (the composite FK target for the tables below)

---

### `runtime.codex_projection_heads`

One row per namespace naming its active generation. Scaffolding, no production callers (see
`runtime.codex_intake_state`).

| Column | Type | Purpose |
|---|---|---|
| `namespace_id` | `UUID` | Primary key; FK → `runtime.namespaces(id)` (no ON DELETE action) |
| `active_generation_id` | `UUID NULL` | With `namespace_id`, FK → `runtime.codex_projection_generations(namespace_id, generation_id)`; NULL while no generation is active |

---

### `runtime.codex_projection_applications`

One row per event a generation applied, with the outcome of applying it. Scaffolding, no production
callers (see `runtime.codex_intake_state`).

| Column | Type | Purpose |
|---|---|---|
| `generation_id` | `UUID NOT NULL` | |
| `namespace_id` | `UUID NOT NULL` | |
| `event_id` | `BIGINT NOT NULL` | |
| `capture_sequence` | `BIGINT NOT NULL` | CHECK `> 0` |
| `status` | `TEXT NOT NULL` | CHECK `IN ('projected', 'partial', 'unsupported', 'malformed', 'excluded')` |
| `issues` | `JSON NOT NULL` | |
| `effect_count` | `INTEGER NOT NULL` | Effects produced; CHECK `>= 0` |
| `applied_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- PRIMARY KEY `(generation_id, event_id)`
- UNIQUE `(generation_id, capture_sequence)`
- FK `(namespace_id, generation_id)` → `runtime.codex_projection_generations(namespace_id, generation_id)`
- FK `(namespace_id, event_id, capture_sequence)` → `runtime.codex_receipt_context(namespace_id, event_id, capture_sequence)`

---

### `runtime.codex_projection_effects`

The effects one application produced, in order. The FK to its application is DEFERRABLE INITIALLY
DEFERRED so an application and its effects insert in one transaction. Scaffolding, no production
callers (see `runtime.codex_intake_state`).

| Column | Type | Purpose |
|---|---|---|
| `generation_id` | `UUID NOT NULL` | |
| `namespace_id` | `UUID NOT NULL` | |
| `event_id` | `BIGINT NOT NULL` | |
| `effect_ordinal` | `INTEGER NOT NULL` | Position within the application; CHECK `>= 0` |
| `capture_sequence` | `BIGINT NOT NULL` | |
| `effect_kind` | `TEXT NOT NULL` | CHECK `IN ('item', 'lifecycle', 'signal', 'usage', 'billing')` |
| `thread_id` | `TEXT NOT NULL` | CHECK not blank |
| `turn_id` | `TEXT NULL` | CHECK not blank when present |
| `item_id` | `TEXT NULL` | CHECK not blank when present |
| `observation` | `JSON NOT NULL` | |

**Constraints:**
- PRIMARY KEY `(generation_id, event_id, effect_ordinal)`
- FK `(generation_id, event_id)` → `runtime.codex_projection_applications(generation_id, event_id)` DEFERRABLE INITIALLY DEFERRED
- FK `(namespace_id, generation_id)` → `runtime.codex_projection_generations(namespace_id, generation_id)`
- FK `(namespace_id, event_id, capture_sequence)` → `runtime.codex_receipt_context(namespace_id, event_id, capture_sequence)`

**Indexes:**
- `idx_codex_effects_thread_order`: `(generation_id, thread_id, capture_sequence, effect_ordinal)` (BTree) — a thread's effects in capture order
- `idx_codex_effects_item_order`: `(generation_id, thread_id, turn_id, item_id, capture_sequence, effect_ordinal) WHERE item_id IS NOT NULL` (BTree partial)
- `idx_codex_effects_kind_order`: `(generation_id, thread_id, effect_kind, capture_sequence, effect_ordinal)` (BTree)

---

### `runtime.codex_item_state`

The reduced state of each item in a generation. Scaffolding, no production callers (see
`runtime.codex_intake_state`).

| Column | Type | Purpose |
|---|---|---|
| `generation_id` | `UUID NOT NULL` | |
| `namespace_id` | `UUID NOT NULL` | |
| `thread_id` | `TEXT NOT NULL` | CHECK not blank |
| `turn_id` | `TEXT NOT NULL` | CHECK not blank |
| `item_id` | `TEXT NOT NULL` | CHECK not blank |
| `terminal` | `BOOLEAN NOT NULL` | |
| `reconciliation_required` | `BOOLEAN NOT NULL` | |
| `first_capture_sequence` | `BIGINT NOT NULL` | CHECK `> 0` |
| `latest_capture_sequence` | `BIGINT NOT NULL` | CHECK `>= first_capture_sequence` |
| `state_codec_version` | `INTEGER NOT NULL` | CHECK `> 0` |
| `state_document` | `JSON NOT NULL` | |

**Constraints:**
- PRIMARY KEY `(generation_id, thread_id, turn_id, item_id)`
- FK `(namespace_id, generation_id)` → `runtime.codex_projection_generations(namespace_id, generation_id)`

**Indexes:**
- `idx_codex_items_stable_order`: `(generation_id, thread_id, first_capture_sequence, turn_id, item_id)` (BTree) — a thread's items in first-seen order

---








### Codex projection tables

Each `runtime.codex_*` table has its own section below.

### `messages.roles` (vocab)

| `id` | `code` |
|---|---|
| 1 | `user` |
| 2 | `assistant` |
| 3 | `system` |

### `messages.messages`

Per-message canonical store. One row per unique canonical-JSON `messages[]` entry, keyed by SHA-256.
Eliminates the N² redundancy of repeating the full conversation tail in every request body. `message_sha256`
is a UNIQUE natural key via CHECK; `id` is the bigint surrogate PK. `role_id` FK replaces the old `role TEXT`
+ CHECK.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `message_sha256` | `TEXT NOT NULL` | 64-char lowercase hex SHA-256 of canonical bytes |
| `body` | `JSONB NOT NULL` | Full canonicalized JSON |
| `byte_size` | `INTEGER NOT NULL` | Length of canonical bytes |
| `role_id` | `BIGINT NOT NULL` | FK → `messages.roles(id)` |
| `first_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `last_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_messages_last_seen`: `last_seen DESC` (BTree) — stale-message eviction

---

## Domain: `system_prompts`

### `system_prompts.blocks` (vocab)

Natural positional key — the value IS the index into the wire `system[]` array. Deliberately diverges from
the `id BIGINT IDENTITY` convention: the classifier strip logic indexes `system[N]` by this value directly.

| `block_index` (PK) | `code` | `description` |
|---|---|---|
| 0 | `billing_header` | Harness-injected per-process billing line. Volatile every process. |
| 1 | `identity_preamble` | System metadata / identity preamble; may carry `cache_control`. |
| 2 | `role_body` | Agent identity prompt (10–80 KB). Hashed for prompt-class identity. |

### `system_prompts.system_prompts`

One row per unique system prompt (content-addressed by SHA-256 of `system[2].text`). The 30 kB main-agent
blob stored once; all requests that share a prompt point here.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `prompt_sha256` | `TEXT NOT NULL` | 64-char lowercase hex content-address |
| `blocks` | `JSONB NOT NULL` | The parsed 3-block array verbatim |
| `first_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `last_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Constraints:**
- `prompt_sha256_is_64_hex`: CHECK `prompt_sha256 ~ '^[0-9a-f]{64}$'`

**Indexes:**
- `idx_system_prompts_sha256`: `prompt_sha256` (BTree) — system prompt lookup

---

### `system_prompts.session_prompts`

Added in migration `20260704000001_session_prompts_capture_ledger.sql`. Per-conversation-start capture
ledger, distinct from `system_prompts.system_prompts` (the class-SHA dedup table). Grain: one row per
conversation start — one `lane='main'` row per session (the first main-lane request carrying a system
array), plus one `lane='subagent'` row per subagent/workflow-subagent invocation with a system array and
`message_count == 1`. `blocks` is JSONB because it holds the full verbatim wire `system[]` array — a
schemaless capture payload, not domain objects to filter/join on. `content_sha256` is an informational
"same as previous" marker (computed over the volatile-stripped blocks); it is never a dedup key or join
target.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `request_id` | `BIGINT NOT NULL UNIQUE` | FK → `requests.requests(id)` ON DELETE CASCADE; the conversation-start request that carried this system array |
| `lane` | `TEXT NOT NULL` | `main` \| `subagent` (`session_prompts_lane_check` CHECK) |
| `subagent_persona` | `TEXT NULL` | Synchronous agent hint read off the wire before the agent matcher binds; may be set even when `agent_id`/`instance_id` are still NULL |
| `agent_id` | `BIGINT NULL` | FK → `agents.agents(id)` ON DELETE SET NULL; stamped by the agent matcher once it resolves the dispatch |
| `instance_id` | `BIGINT NULL` | FK → `agents.instances(id)` ON DELETE SET NULL; stamped by the agent matcher once it resolves the sub-agent instance |
| `blocks` | `JSONB NOT NULL` | Full verbatim wire `system[]` array |
| `content_sha256` | `TEXT NULL` | Informational "same as previous" marker (SHA-256 over the volatile-stripped blocks); never indexed directly, never a dedup key |
| `altered` | `BOOLEAN NOT NULL DEFAULT FALSE` | TRUE when the composer spliced `system[2]` (main/PrimaryFirst lane only) |
| `alteration_used` | `BOOLEAN NOT NULL DEFAULT FALSE` | Confirmed TRUE once the response shows the splice took effect |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Constraints:**
- `session_prompts_lane_check`: CHECK `lane IN ('main', 'subagent')`

**Indexes:**
- `idx_session_prompts_session_lane`: `(session_id, lane) INCLUDE (content_sha256)` (BTree) — `content_sha256` rides as an index-only payload, never its own index
- `idx_session_prompts_agent_id`: `agent_id WHERE NOT NULL` (BTree partial)
- `idx_session_prompts_instance_id`: `instance_id WHERE NOT NULL` (BTree partial)
- `uq_session_prompts_one_main_per_session`: `session_id WHERE lane = 'main'` (BTree unique partial) — enforces one main-lane row per session at the database level

---

## Domain: `rules`

### `rules.kinds` (vocab)

Seeded: `text_substring` (1), `xml_tag` (2), `lazy_section` (3), `inject_reminder` (4).

### `rules.actions` (vocab)

Seeded: `drop` (1), `replace` (2), `append` (3).

### `rules.sources` (vocab)

Seeded: `toml` (1), `ui` (2).

### `rules.rules`

Runtime CRUD, DB-only (authored via the inspect API / MCP `*_filter_rule` tools; no bootstrap-file write-through). `uuid` is the stable external identifier;
`id` is the bigint PK. `kind_id`, `action_id`, `source_id` are FK lookups (replacing CHECK constraints).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL` | External identifier for CRUD operations |
| `kind_id` | `BIGINT NOT NULL` | FK → `rules.kinds(id)` |
| `value` | `TEXT NOT NULL` | Substring or tag name to match |
| `action_id` | `BIGINT NOT NULL` | FK → `rules.actions(id)` |
| `text` | `TEXT NULL` | Replacement/appended text; NULL when `action='drop'` |
| `enabled` | `BOOLEAN NOT NULL DEFAULT TRUE` | |
| `source_id` | `BIGINT NOT NULL` | FK → `rules.sources(id)` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` (`20261209110007_rules_project_id.sql`). Set: the rule fires only on requests whose `project_id` is this one. NULL: global, fires on every request. The `project_path` column is gone (#664, `20261221100001_rules_drop_project_path.sql`) |
| `sort_order` | `INTEGER NOT NULL DEFAULT nextval('rules.rules_sort_order_seq')` | Operator-controlled application order (ascending). Consumers order by `(sort_order ASC, id ASC)` — duplicates are permitted by design (no UNIQUE, to allow swap/reorder UPDATEs) |
| `trigger_token` | `TEXT NULL` | `lazy_section`/`inject_reminder` rules only: token (e.g. `!!CHROME!!`) whose appearance in assistant text re-injects the associated content as a `<system-reminder>`. NULL for every other kind |
| `inject_text` | `TEXT NULL` | For `lazy_section` rules: overrides the re-injected content when `trigger_token` fires, instead of the extracted section text. NULL falls back to extracting the section from the request body |
| `title` | `TEXT NULL` | Operator-authored display name for the rule. NULL when unset — consumers derive a fallback title from `kind`/`value`/`action` instead. Empty string is never stored; the API normalizes it to NULL |

**Trigger:** `trg_filter_rules_row_changed` — on `rules.rules`; NOTIFY `proxy.row_changed`

**Project state triggers:** `trg_rules_generation_ins` / `_del` (once per
statement that changed rows) and `trg_rules_generation_upd` (per row that changed) bump the `filter_rules` row
of `memory.change_generations`, and each process's `FilterService` reloads the table when it moves.

**Index:** `rules_project_id` on `project_id` (partial: not null).

### `rules.volatile_line_patterns`

Operator-authored regex patterns applied to a block's text before computing `prompt_sha256`. Matching lines
are stripped for classification purposes only — bytes forwarded upstream are byte-identical to what the client
sent.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate |
| `name` | `TEXT NOT NULL` | Human-readable pattern name |
| `pattern` | `TEXT NOT NULL` | Regex pattern |
| `applies_to_block_index` | `INTEGER NOT NULL` | FK → `system_prompts.blocks(block_index)` |
| `enabled` | `BOOLEAN NOT NULL DEFAULT TRUE` | |
| `notes` | `TEXT NULL` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_volatile_line_patterns_applies_to_block_index`: `applies_to_block_index` (BTree)

---

## Domain: `requests`

### Vocabulary tables

| Table | Seeded values |
|---|---|
| `requests.methods` | `GET`(1) `POST`(2) `PUT`(3) `PATCH`(4) `DELETE`(5) `HEAD`(6) `OPTIONS`(7) `TRACE`(8) `CONNECT`(9) |
| `requests.statuses` | `pending`(1) `streaming`(2) `complete`(3) `error`(4) |
| `requests.turn_types` | `user_prompt`(1) `tool_loop`(2) `continuation`(3) |
| `requests.turn_origins` | `primary`(1) `title_sidecar`(2) `subagent`(3) `advisor_sidecar`(4) `quota_probe`(5) `primary_first`(6) `monitor_sidecar`(7) `count_tokens_sidecar`(8) `web_fetch_sidecar`(9) `steered`(10) `workflow_subagent`(11) `next_input_suggestion_sidecar`(12). `subagent`/`workflow_subagent` are classified from the system-prompt persona / `running inside a workflow script` marker on **every** request in a sub-agent's lineage — including `tool_loop` continuations — not just its first turn, so cross-session mailbox/steerer reminders never land on a sub-agent's tool loop. |
| `requests.delta_change_kinds` | `added`(1) `removed`(2) |
| `requests.delta_removed_reasons` | `compaction`(1) `tail_rebuild`(2) `unknown`(3) |
| `requests.author_kinds` | `operator`(1) `harness`(2) `agent`(3) `unknown`(4); FK target of `requests.requests.author_kind_id` (NOT NULL DEFAULT 4) |

### `requests.requests`

Single plain table. **Single write semantics (mike#752):** a captured request is INSERTed exactly once, when it
completes or aborts, with every column final: `status_id`, `completed_at`, `request_number`,
`predecessor_request_id`, `predecessor_rule_id`, `agent_instance_id`, `operator_turn_id`, `intercepted`,
`correction_request_id`, `sent_envelope` and `sent_message_count`. While the request is in flight it lives in
the proxy's memory (the `RequestStore`), and its id is reserved from `requests.requests_id_seq`. Nothing on the
capture path UPDATEs the row afterwards, so the capture path stores only `complete` and `error` (`pending` and
`streaming` are no longer written; rows with those statuses are from builds before this change).
`operator_turn_id` and `agent_instance_id` are `DEFERRABLE INITIALLY DEFERRED` foreign keys
(`requests_operator_turn_id_fkey`, `requests_agent_instance_id_fkey`, migration
`20261229100000_requests_turn_and_instance_fk_deferred.sql`), so the request can name a turn or an agent
instance that the same transaction inserts after it.

Enum text columns from earlier versions (`method`, `status`, `turn_type`, `turn_origin`) are now FK lookups
(`method_id`, `status_id`, `turn_type_id`, `turn_origin_id`). Error text moved to `requests.errors`.

`operator_turn_id` is the canonical turn-membership fact, stamped by the Rust classifier when a turn is opened
or extended. A `subagent` request with a `claude_code_agent_id` takes the turn of the request that dispatched its
agent and stays NULL until that dispatch's result names the agent; a `subagent` or `workflow_subagent` request of an
agent a Workflow script started takes the turn of the request whose Workflow call carries the same
`claude_code_prompt_id`. A side call that carries an agent's `claude_code_agent_id` (`agent_label_sidecar`, an agent's
`web_fetch_sidecar`) takes its agent's turn the same way; migration `20261205100100` moved the ones stamped before.
Only a request without an agent id takes the turn open at its time (#637). `agent_instance_id` and `operator_turn_id` are declared as plain bigint here; their FKs are added
in a trailing `ALTER TABLE` block (see FK Cycle section below).

`predecessor_request_id`, `predecessor_rule_id` and `request_number` are fixed when the row is INSERTed: the
predecessor comes from the message bridge planned in the same transaction as the INSERT (`plan_message_bridge`),
planned unconditionally rather than gated on the delta set being non-empty (an identical re-send still has a
predecessor), and `request_number` is the request's send-order number from the session's live state. The session-timeline
listing and `fetch_request_number` read the stored columns directly; the single-row detail path still
recomputes the predecessor live from the same lineage rule. The predecessor is chosen in
`store/persistence/messages/predecessor.rs`. A body carrying `thread` (Claude Code 2.1.278+) decides it: a
`continue` takes the request whose response carried `thread.previous_message_id` (rule `thread_link`), a
`create` has none (`thread_start`). Without `thread`, or when a continue's link does not resolve, the lane
rule applies (`lane_fallback`, a guess): the latest earlier request in the lane, scoped for a `subagent` or
`workflow_subagent` row to the same `agent_instance_id`, never a main-thread request for a subagent without an
instance. `none` means no candidate. This is a different fact from the dispatching primary request the listing
exposes as `dispatch_request_id`.

The same step decides which of the request's messages are already stored, so the bridge reuses their
`messages.messages` rows instead of inserting copies. A request compared with a predecessor (`lane_fallback`
without `thread`, `thread_restart`) reuses the messages of the predecessor's whole conversation
(`chain_bridge.rs`: the predecessor and every request it reaches back through `thread_link`), not only the
predecessor's own bridge rows, which for a continuation hold only its new messages. Every request also reuses
the messages its session stored in its latest requests (`fetch_session_known_messages` in `reads.rs`: the
latest 32 requests for continuations and full resends, 512 for `thread_start` and `thread_restart`, which are
rare and repeat the session's opening and older turns). Messages are never matched across sessions. Until
2026-11-24 a full resend whose predecessor was a continuation, a new thread and a side call stored their
messages again; the Wright check `repeated_messages` reports a rule that stores repeats again. Historical rows were populated by the one-shot `mike backfill-predecessors`
command; the columns are NULL on rows that never took the snapshot path, and `predecessor_rule_id` is NULL on
every row captured before 2026-11-17.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` |
| `method_id` | `BIGINT NOT NULL` | FK → `requests.methods(id)` |
| `path` | `TEXT NOT NULL` | Request path (e.g. `/v1/messages`) |
| `model` | `TEXT NULL` | Model string from request params |
| `is_streaming` | `BOOLEAN NOT NULL` | Whether the request asked for SSE streaming |
| `message_count` | `INTEGER NOT NULL` | Number of messages in the request body |
| `is_tool_loop` | `BOOLEAN NOT NULL` | Whether request is a tool-loop follow-up |
| `status_id` | `BIGINT NOT NULL` | FK → `requests.statuses(id)` |
| `request_headers` | `JSONB NULL` | Raw request headers |
| `params` | `JSONB NOT NULL` | Full request params (model, max_tokens, etc.) |
| `last_user_message` | `TEXT NOT NULL` | Extracted last user message text |
| `human_prompt` | `TEXT NOT NULL` | Full extracted operator prompt text (no truncation) |
| `turn_type_id` | `BIGINT NOT NULL` | FK → `requests.turn_types(id)` |
| `turn_origin_id` | `BIGINT NOT NULL` | FK → `requests.turn_origins(id)` |
| `subagent_persona` | `TEXT NULL` | Extracted persona label when `turn_origin='subagent'` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Set at intercept time |
| `completed_at` | `TIMESTAMPTZ NULL` | Set at terminal write; NULL = in-flight |
| `persisted_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Wall clock when row was written to DB |
| `request_body` | `BYTEA NULL` | Full wire-form request body bytes |
| `filtered_request_body` | `BYTEA NULL` | Post-filter body bytes when filter was applied |
| `intercepted` | `BOOLEAN NOT NULL DEFAULT FALSE` | TRUE when response was suppressed and replaced by a correction request |
| `correction_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; self-referential |
| `agent_instance_id` | `BIGINT NULL` | Plain bigint; FK added via ALTER (see FK Cycle) → `agents.instances(id)` ON DELETE SET NULL |
| `operator_turn_id` | `BIGINT NULL` | Plain bigint; FK added via ALTER (see FK Cycle) → `memory.operator_turns(id)` ON DELETE SET NULL |
| `claude_code_prompt_id` | `TEXT GENERATED ALWAYS AS (...) VIRTUAL` | The `x-claude-code-prompt-id` header read from `request_headers` (`20261205060300`); the operator prompt the request serves. A Workflow-started agent carries its launching prompt's id. Not indexed: reach it through a request id or the session's Workflow calls |
| `claude_code_agent_id` | `TEXT NULL` | Captured `x-claude-code-agent-id` header, sent on every sub-agent request (Agent- and Workflow-started) and on agent label side calls. Matched within a session to `agents.dispatches.worker_producer_id`; not indexed, the session index narrows the rows first |
| `predecessor_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; self-referential. Preceding request in the same session/agent-instance chain |
| `predecessor_rule_id` | `SMALLINT NULL` | FK → `requests.predecessor_rules(id)` (`thread_link`=1, `thread_start`=2, `lane_fallback`=3, `none`=4): which rule chose `predecessor_request_id`. NULL on rows captured before 2026-11-17 |
| `request_number` | `BIGINT NULL` | 1-based session-chronological ordinal, ordered by `(created_at, id)` |
| `transformation_manifest` | `JSONB NULL` | Opaque per-request `TransformationManifest` (`crates/mike-base/src/wire/manifest.rs`): ordered original→sent deltas keyed by SHA256 + byte ranges, never content bytes. Each stage entry run by `pipeline::run` carries `duration_us`, the time that stage took on the request path (absent on rows before 2026-12-02 and for the steerer drain). Unindexed — read whole per request, never filtered on. `schema_version` 2 (#633) adds an optional `state` object, `{settings_version, boot_generation, session_kind, kind_rule, context_id}`, set before the stages run (`proxy/engine/state_stamp.rs`); a request that skips mutation carries none, and a version 1 manifest reads without it |

**Indexes:**
- `brin_requests_created_at`: `created_at` BRIN(32)
- `idx_requests_session_id`: `session_id` (BTree)
- `idx_requests_project_created_desc`: `(project_id, created_at DESC)` (BTree)
- `idx_requests_correction_request_id`: `correction_request_id WHERE NOT NULL` (BTree partial)
- `requests_agent_instance_id_idx`: `agent_instance_id WHERE NOT NULL` (BTree partial)
- `idx_requests_inflight_session`: `session_id WHERE status_id IN (1,2)` (BTree partial) — in-flight detection; it matches only `pending`/`streaming` rows left by builds before mike#752, since in-flight requests are no longer stored (readers merge them in from memory)
- `idx_requests_model_created_at`: `(model, created_at DESC) WHERE model IS NOT NULL` (BTree partial)
- `idx_requests_session_completed`: `(session_id, completed_at) WHERE completed_at IS NOT NULL` (BTree partial)
- `idx_requests_status_created_at`: `(status_id, created_at DESC)` (BTree)
- `idx_requests_turn_origin_created_at`: `(turn_origin_id, created_at DESC)` (BTree)
- `idx_requests_operator_turn_id`: `operator_turn_id WHERE NOT NULL` (BTree partial)
- `idx_requests_session_created_id`: `(session_id, created_at, id)` (BTree) — backs the write-path `request_number` count and the read-path chronological ordering

**Trigger:** `trg_requests_row_changed` — AFTER INSERT OR UPDATE OR DELETE; NOTIFY `proxy.row_changed`

**NUL characters** (temet-ai/mike#156). Postgres stores no NUL character in `jsonb` or
`text`. `request_body` is `bytea` and keeps the body byte for byte, `\u0000` escapes and
raw NUL bytes included; it is the complete copy. In every derived column a NUL is stored as
U+2400 `␀` (`store/persistence/text_sanitize.rs`): `last_user_message`, `human_prompt`,
`request_headers`, `params`, `messages.messages.body` (whose `message_sha256` is then the
hash of the cleaned canonical bytes), `tools.uses.input`, `tools.results.content`,
`responses.stream_blocks.content` on the terminal retry and `memory.operator_turns.user_prompt`.
A request whose body carries a NUL keeps `request_envelope` NULL, so body compaction never
drops its raw body. A `␀` in a derived column can therefore stand for either character;
read `request_body` when it matters. If a derived row is still refused, the request row and
raw body are kept and only the derived rows are dropped (see
[`CAPTURE_OUTAGES.md`](CAPTURE_OUTAGES.md)).

---

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `request_body_size` | integer |
| `request_envelope` | bytea |

Columns of the sent (upstream) body, added by `20261123170000_requests_sent_content.sql`. The sent
body is stored as content, never as byte offsets into `request_body`, so it rebuilds after
`request_body` is cleared (`store/persistence/sent_content/`):

| Column | Definition | Purpose |
|---|---|---|
| `sent_envelope` | bytea NULL | Set only when the sent body differs from the original outside `messages`: the sent body with its top-level `messages` array emptied, and its `tools` array emptied when the sent tools are byte-identical to the original's. An empty `tools` array is filled from `requests.tools`; tools mike changed stay inline (an emptied tools array is written `[ ]` so it is not refilled). NULL means the sent envelope is `request_envelope`. |
| `sent_message_count` | integer NULL | Set when the sent body has a different number of messages from the original; `requests.sent_messages` then holds every sent message. CHECK `>= 0` (NOT VALID). |
| `sent_patch_start`, `sent_patch_end`, `sent_patch_bytes` | integer, integer, bytea | Legacy: an envelope byte patch into `request_body`. No longer written; read only for rows with no content-level sent data (`mike backfill-sent-content` converts rows that still have `request_body`). `requests.deltas.sent_patch_*` is the per-message half, also legacy. |

The sent body is read as: the original messages (from `requests.messages`) with the
`requests.sent_messages` rows replacing theirs at the same ord (or exactly the
`sent_message_count` rows of `requests.sent_messages`), spliced into `sent_envelope` (or
`request_envelope`), tools from `requests.tools` when the envelope's `tools` array is empty.

### `requests.methods` (vocab)

Baseline lookup of HTTP methods. FK target of `requests.requests.method_id` and
`remote_control.calls.method_id` (the latter reuses it rather than adding a parallel vocabulary).
Deliberately not indexed from either side: the rows are never deleted.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Method name |

Seeded: `GET` (1), `POST` (2), `PUT` (3), `PATCH` (4), `DELETE` (5), `HEAD` (6), `OPTIONS` (7),
`TRACE` (8), `CONNECT` (9).

---

### `requests.statuses` (vocab)

Baseline lookup of request lifecycle states. FK target of `requests.requests.status_id`;
`idx_requests_inflight_session` treats ids 1 and 2 as in flight. Since mike#752 the capture path writes only `complete` and `error`; `pending` and `streaming` remain seeded for rows written earlier.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | State name |

Seeded: `pending` (1), `streaming` (2), `complete` (3), `error` (4).

---

### `requests.turn_types` (vocab)

Baseline lookup of turn types. FK target of `requests.requests.turn_type_id`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Turn type |

Seeded: `user_prompt` (1), `tool_loop` (2), `continuation` (3).

---

### `requests.turn_origins` (vocab)

Lookup of where a request came from (the primary thread, a sidecar, a sub-agent). FK target of
`requests.requests.turn_origin_id`. Seeded with ids 1–6 at baseline and extended one row per
migration since; every `INSERT` uses `OVERRIDING SYSTEM VALUE` and resets the sequence.
`subagent`/`workflow_subagent` are classified on every request in a sub-agent's lineage, not just
its first turn (see the vocabulary summary above).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Origin name |

Seeded: `primary` (1), `title_sidecar` (2), `subagent` (3), `advisor_sidecar` (4), `quota_probe`
(5), `primary_first` (6) (baseline); `monitor_sidecar` (7,
`20260609000002_add_monitor_sidecar_turn_origin.sql`); `count_tokens_sidecar` (8,
`20260609000003_add_count_tokens_sidecar_turn_origin.sql`); `web_fetch_sidecar` (9,
`20260610000002_add_web_fetch_sidecar_turn_origin.sql`); `steered` (10,
`20260613000002_steering_schema.sql`); `workflow_subagent` (11,
`20260618000001_add_claude_code_agent_id.sql`); `next_input_suggestion_sidecar` (12,
`20260702000001_add_next_input_suggestion_sidecar_turn_origin.sql`).

---

### `requests.author_kinds` (vocab)

Added by `20260811010000_requests_author_kind.sql` ([issue #105](https://github.com/temet-ai/mike-private/issues/105)):
who authored the turn — the operator, the Claude Code harness, or an agent. The same migration added
`requests.requests.author_kind_id BIGINT NOT NULL DEFAULT 4` (FK `requests_author_kind_id_fkey`,
added NOT VALID then validated; index `idx_requests_author_kind_id`), set in the same INSERT that
writes the request row (`store/persistence/request_write.rs`) and re-classified by the origin
backfill (`store/persistence/origin_backfill.rs`). Historical rows keep `unknown`; no backfill ran.
Read by the turn-fact classifier (`turn_facts/classify_load.rs`), the prompt stream
(`prompt_stream/j2_text.sql`), `dossier_parity_dispositions.sql` and the learning proposal queue.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Author kind |

Seeded: `operator` (1), `harness` (2), `agent` (3), `unknown` (4).

---






### `requests.messages`

Ordered FK bridge per request. One row per `(request, ord)` pair. The content SHA comes via JOIN to
`messages.messages`; there is no denormalized `message_sha256` mirror column.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `message_id` | `BIGINT NOT NULL` | FK → `messages.messages(id)` |
| `ord` | `INTEGER NOT NULL` | 0-based message position (CHECK >= 0) |

**Indexes:**
- `idx_request_messages_request_id`: `request_id` (BTree)
- `idx_request_messages_message_request`: `(message_id, request_id)` (BTree); the first entry of a message is the request that stored it (Wright's `repeated_messages`). Replaced `idx_request_messages_message_id` in `20261205120000`/`20261205120001`

---

### `requests.sent_messages`

Added by `20261123170100_requests_sent_messages.sql`. One row per sent message whose content or
`cache_control` differs from the original message at the same ord, or one row per sent message when
`requests.requests.sent_message_count` is set. Written at capture from the in-memory original and
sent bodies (`sent_content/live.rs`) or by `mike backfill-sent-content` from `request_body` plus the
legacy patches. Bodies go through the same canonical, `cache_control`-stripped form and dedupe as
`requests.messages`, reusing the request's own or its predecessor's message rows by id.

| Column | Type | Purpose |
|---|---|---|
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `ord` | `INTEGER NOT NULL` | Position in the sent body's message list (CHECK >= 0) |
| `message_id` | `BIGINT NOT NULL` | FK → `messages.messages(id)` |
| `cache_control` | `JSONB NULL` | The sent message's `cache_control` placements, same shape as `requests.messages.cache_control` |

**Primary key:** `(request_id, ord)`

**Indexes:**
- `idx_sent_messages_message_id`: `message_id` (BTree); the orphaned-message sweep checks it

---

### `requests.deltas`

Per-request immutable delta fact table. One row per message change (added or removed) relative to the
request's predecessor (see `requests.requests.predecessor_rule_id`). When the predecessor comes from a
thread link (`continue`) or there is none, every row is `added` and none is `removed`, because the body holds
only the new messages; `removed` rows arise only under the lane rule. Write-once at snapshot time. `predecessor_request_id` is
a real FK ON DELETE SET NULL (not a soft reference).

`change_kind_id` and `removed_reason_id` are FK lookups (replacing the old TEXT CHECK columns). `role`,
`byte_size`, and `body` are not stored on this table — every read (`fetch_request_deltas_by_id`) sources
them by JOIN on `message_id` against `messages.messages`/`messages.roles` instead, since they were
byte-identical to the message's own row on every sampled write and the duplicate copy accounted for 98.6%
of the table's row content.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `predecessor_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `message_id` | `BIGINT NOT NULL` | FK → `messages.messages(id)`; also the source of `role`/`byte_size`/`body` on read |
| `change_kind_id` | `BIGINT NOT NULL` | FK → `requests.delta_change_kinds(id)` |
| `ord` | `INTEGER NOT NULL` | Position in the request's message list (CHECK >= 0) |
| `removed_reason_id` | `BIGINT NULL` | FK → `requests.delta_removed_reasons(id)`; required on `removed` rows |
| `computed_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When delta was computed |

**Constraints:**
- `request_deltas_reason_only_on_removed`: `(change_kind_id=1 AND removed_reason_id IS NULL) OR (change_kind_id=2 AND removed_reason_id IS NOT NULL)`

**Indexes:**
- `idx_request_deltas_request_id`: `request_id` (BTree)
- `idx_request_deltas_session_request`: `(session_id, request_id) INCLUDE (change_kind_id, message_id, ord)` (BTree) — serves the `find_text` message scan; replaced `idx_request_deltas_session_id`
- `idx_request_deltas_message_id`: `message_id` (BTree)
- `idx_request_deltas_removed_reason`: `removed_reason_id WHERE NOT NULL` (BTree partial) — find all compactions

---

### `requests.predecessor_rules` (vocab)

FK target of `requests.requests.predecessor_rule_id`. `id` `SMALLINT` primary key, `code` `TEXT NOT NULL UNIQUE`:
`thread_link`(1) the request whose response carries the body's `thread.previous_message_id`; `thread_start`(2)
`thread.type = create`, no predecessor; `lane_fallback`(3) the latest earlier request in the same lane, a guess;
`none`(4) no candidate.

---

### `requests.delta_change_kinds` (vocab)

Baseline lookup. FK target of `requests.deltas.change_kind_id`; the
`request_deltas_reason_only_on_removed` CHECK on `requests.deltas` keys on ids 1 and 2.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Change kind |

Seeded: `added` (1), `removed` (2).

---

### `requests.delta_removed_reasons` (vocab)

Baseline lookup. FK target of `requests.deltas.removed_reason_id`, required on `removed` rows.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Why the message left the conversation |

Seeded: `compaction` (1), `tail_rebuild` (2), `unknown` (3).

---



### `requests.diagnostics`

One row per weasel-pattern analyzer finding. Every field carries the full analyzer-emitted bytes.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `category` | `TEXT NOT NULL` | Weasel category (e.g. `justifying_shortcuts`) |
| `analyzer` | `TEXT NOT NULL` | Analyzer identifier (e.g. `weasel`) |
| `advice` | `TEXT NOT NULL` | Full advice text |
| `matched_text` | `TEXT NOT NULL` | Full matched span |
| `match_range` | `JSONB NULL` | Byte/char range of the match; NULL when analyzer did not pin a span |
| `other_hits` | `JSONB NOT NULL DEFAULT '[]'` | Auxiliary match ranges |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Analyzer timestamp |

**Indexes:**
- `idx_request_diagnostics_request_id`: `request_id` (BTree)
- `idx_request_diagnostics_analyzer_created_at`: `(analyzer, created_at DESC)` (BTree)
- `idx_request_diagnostics_category_created_at`: `(category, created_at DESC)` (BTree)
- `idx_request_diagnostics_created_at`: `created_at DESC` (BTree) — unfiltered time-window scan

---

### `requests.diagnostic_decisions`

One row per phrase finding as it was detected, whether it was kept, and when a reminder carried it. `requests.diagnostics` holds the findings in effect: a dropped finding is moved from there to `requests.diagnostic_withdrawals` and its decision stays here. `request_id` has no foreign key, because a decision can be stored before the request's row.

| Column | Type | Meaning |
|---|---|---|
| `request_id`, `category`, `match_start` | `BIGINT`, `TEXT`, `INTEGER` | Primary key. `match_start` and `match_end` are byte offsets in the reply |
| `analyzer`, `matched_text`, `advice` | `TEXT` | The finding as detected |
| `kept` | `BOOLEAN` | False when the finding was dropped |
| `decided_by` | `TEXT` | `place_rule` (quoted, code or copied text), `answer` or `no_answer` |
| `written_as` | `TEXT` | `own_words`, `quoted`, `code` or `copied` |
| `record_id` | `BIGINT NULL` | The `decisions.records` row that was asked |
| `delivered_at`, `delivered_request_id` | `TIMESTAMPTZ`, `BIGINT`, both `NULL` | When a reminder carried the finding, and in which request. No request when the client carried it |
| `other_hits`, `found_at` | `JSONB`, `TIMESTAMPTZ`, both `NULL` | As detected. A finding that was dropped before it was stored exists only here |

The first decision that is stored counts. A replay with another answer changes neither it nor the findings: `store_phrase_decisions` stores first and then acts on the view `requests.findings_decided`, in one transaction, and the finding held in memory follows the same view.

### `requests.diagnostic_withdrawals`

Every finding that was deleted from `requests.diagnostics` because the stored decision drops it, with each column it had: `diagnostic_id` (its old `id`), `request_id` (cascades with the request), `category`, `match_start`, `analyzer`, `advice`, `matched_text`, `match_range`, `other_hits` and `created_at`, and `withdrawn_at` and `restored_at`. `requests.withdraw_findings(ids)` deletes and keeps them in one statement; nothing else deletes a finding for a decision.

`requests.restore_findings(ids bigint[] DEFAULT NULL)` puts them back as they were, all or the withdrawals with the given ids, and returns `restored` for each. It is false where the finding was captured again since, or withdrawn again later: the newer one stands. A restored finding counts as kept in `requests.findings_decided` and is not withdrawn again.

### `requests.response_cuts`

Where the interceptor cut a reply. `request_id` is the primary key. `word`, `word_start` (byte offset) and `sentence` say what was cut; `judged_weasel`, `judged_probability` and `judged_at` hold what `weasel_after` answered, or are all `NULL`.

### `requests.tools`

One row per tool **declared** in `body.tools[]`, preserving declaration order. Semantically distinct from
`tools.uses` (tools invoked by the model, not declared in the request).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `ord` | `INTEGER NOT NULL` | 0-based declaration order |
| `tool_name` | `TEXT NOT NULL` | Full declared tool name, no truncation |
| `definition_id` | `BIGINT NULL` | FK → `tools.definitions(id)` ON DELETE RESTRICT; the content-addressed schema for this declaration. NULL on every row captured before migration `20260721060000` — `mike backfill-tool-definitions` populates it from `request_body`; the live write path always sets it |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_request_tools_request`: `request_id` (BTree)
- `idx_request_tools_name`: `tool_name` (BTree)
- `idx_request_tools_definition_id`: `definition_id` (BTree)

---

### `requests.errors`

One row per request that terminated with `status_id = 4` (error). The full error message text, never
truncated.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `message` | `TEXT NOT NULL` | Full error text |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_request_errors_request_id`: `request_id` (BTree)

---

### `requests.response_intercepts`

Added by `20260921130000_response_intercepts.sql` ([issue #318](https://github.com/temet-ai/mike-private/issues/318)).
Durable evidence that a response-replacing path ran: one row per decision, keyed by session so it
survives a request row that was never persisted (fallback id), and by request when one exists.
Before it, the only proof a weasel intercept fired was a log line. Written by
`PersistHandle::insert_response_intercept` (`store/persistence/response_intercepts.rs`) from the
weasel intercept (`weasel_intercept/`). No REST route, MCP tool or
worker reads it yet; only the e2e test `weasel_intercept_evidence.rs` does.

`outcome`: `weasel_correction` (the streamed answer was discarded and a correction request sent;
`subject` is the forbidden word), `proxy_tool_answer` (no longer written: mike declares and answers no tool of its own; the CHECK still allows it for old rows, whose
`subject` is the tool name), `not_scanned_buffered` (intercept armed but the upstream
response was not an event stream, so no scan ran; `subject` NULL).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request whose response was replaced or left unscanned, NULL when it was never persisted or has been deleted |
| `outcome` | `TEXT NOT NULL` | CHECK `IN ('weasel_correction', 'proxy_tool_answer', 'not_scanned_buffered')` |
| `subject` | `TEXT NULL` | The forbidden word (the tool name on old `proxy_tool_answer` rows); NULL for `not_scanned_buffered` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_response_intercepts_session_created`: `(session_id, created_at DESC)` (BTree)
- `idx_response_intercepts_request`: `request_id WHERE request_id IS NOT NULL` (BTree partial)
- `brin_response_intercepts_created_at`: `created_at` (BRIN)

---


### `requests.system_prompts`

One row per request that carried a classifiable system prompt. `override_id` is a plain bigint; its FK to
`overrides.overrides(id)` is added in the trailing ALTER block (the overrides schema is created after the
requests block).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `prompt_sha256` | `TEXT NULL` | Fingerprint for dedup and debugging; not indexed, never a join key |
| `override_id` | `BIGINT NULL` | Plain bigint; FK added via ALTER → `overrides.overrides(id)` |
| `system_prompt_id` | `BIGINT NULL` | FK → `system_prompts.system_prompts(id)`; set by the capture write from the registry insert's `RETURNING id`; the join key for every reader. NULL when the request carried no classified prompt |
| `override_applied` | `BOOLEAN NOT NULL DEFAULT FALSE` | Whether the override was applied |
| `unknown_blocks` | `JSONB NULL` | Structural-mismatch payload when shape couldn't be classified |
| `filter_modified` | `BOOLEAN NOT NULL DEFAULT FALSE` | Whether the filter pipeline modified the prompt |

**Indexes:**
- `idx_request_system_prompts_override_id`: `override_id` (BTree)
- `idx_request_system_prompts_sysprompt_id`: `system_prompt_id` (BTree)

---

### `requests.system_prompt_firing_rules`

Ordered FK junction table recording which `rules.rules` fired (in fire order) for a request's system-prompt
observation. Replaces the old `firing_rule_ids uuid[]` array column.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_system_prompt_id` | `BIGINT NOT NULL` | FK → `requests.system_prompts(id)` ON DELETE CASCADE |
| `filter_rule_id` | `BIGINT NOT NULL` | FK → `rules.rules(id)` ON DELETE RESTRICT |
| `ord` | `INTEGER NOT NULL` | 0-based fire order (CHECK >= 0) |

**Indexes:**
- `idx_rsp_firing_rules_filter_rule_id`: `filter_rule_id` (BTree)

---

### `requests.request_bodies_v`

Added in migration `20260610000004_capture_inspection_views.sql`, one of four capture-inspection views
(the sibling `requests.requests_v` is not documented here — it carries no columns beyond
`requests.requests` with its lookup FKs resolved to codes). Decodes the captured wire body to `jsonb` and
materializes the full system-prompt text per row. Only rows with a non-NULL `request_body` appear (nothing
to decode otherwise). Every value is full-content, never sliced, per
`.claude/rules/agent-behavior-and-data.md`.

Columns: `request_id`, `model`, `created_at`, `body` (full wire payload as jsonb), `is_subagent` (billing
marker `cc_is_subagent=true` found anywhere in the raw body text), `system_text` (full text of all system
blocks, `\n\n`-joined in wire order, or the bare string when the API shape is a plain string), `system_len`
(char length of `system_text`), `system_block_count`, `persona_text` (full text of system block index 2,
the persona block; NULL when the system array has fewer than 3 blocks).

`tools.uses_v` (below) LEFT JOINs this view for `is_subagent`/`persona_text`, reading NULL — honest
"unknown", not false — when the owning request carries no captured body.

### `requests.sessionless_requests`

Requests that arrive with no usable `x-claude-code-session-id`. The proxy forwards them unchanged and
keeps them here, so no session owns them. Claude Code sends several control-plane calls this way:
`GET /v1/mcp_servers`, `POST /v1/design/mcp`, `POST /v1/code/sessions` (creating a Remote Control
channel) and `GET /v1/ultrareview/quota`. Columns: `reason` (`missing_session_header`,
`malformed_session_header`, `non_utf8_session_header`), `method`, `path`, `query`, `user_agent`,
`request_headers` (`[name, value]` pairs, with credentials masked), `request_body` (whole),
`response_status`, `response_headers`, `response_body`, `response_body_size` (every byte upstream sent) and
`response_body_refused`. When the body was larger than `max_response_body_bytes`, `response_body` is NULL
and this column is true: the body is refused whole, never shortened. `status` is `complete`, `error` or
`aborted` (the client went away first). Also `error`, `created_at` and `completed_at`.

---

## Domain: `responses`

### Vocabulary tables

- `responses.statuses`: HTTP status codes 100–599 (PK = status code; FK target for `responses.responses.response_status`)
- `responses.stop_reasons`: `end_turn`(1) `max_tokens`(2) `stop_sequence`(3) `tool_use`(4) `pause_turn`(5) `error`(6) `refusal`(7)
- `responses.stream_block_types`: `text`(1) `thinking`(2) `tool_use`(3) (FK target for `responses.stream_blocks.block_type_id`)
- `responses.stream_delta_types`: `text`(1) `thinking`(2) `input_json`(3)

### `responses.responses`

One row per terminal request — absent means in-flight or error-before-response. Write-once, in the same
`record_request` transaction as the request row (`snapshot_terminal` calls it). Four `GENERATED ALWAYS AS STORED` columns hoist typed token counts out of
the `token_usage` JSONB at write time, so per-turn sums are `SUM(col)` instead of read-time JSONB parsing.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `response_status` | `SMALLINT NOT NULL` | FK → `responses.statuses(id)` (HTTP status code) |
| `response_headers` | `JSONB NOT NULL DEFAULT '[]'` | Response headers |
| `response_body` | `BYTEA NOT NULL DEFAULT '\x'` | Body bytes; empty for streaming |
| `upstream_request_id` | `TEXT NULL` | Anthropic `request-id` response header |
| `upstream_message_id` | `TEXT NULL` | SSE `message_start.message.id` (streaming only) |
| `token_usage` | `JSONB NOT NULL DEFAULT '{}'` | Full token accounting JSONB; source of truth |
| `input_tokens` | `BIGINT GENERATED STORED` | Hoisted from `token_usage->>'input_tokens'` |
| `output_tokens` | `BIGINT GENERATED STORED` | Hoisted from `token_usage->>'output_tokens'` |
| `cache_creation_input_tokens` | `BIGINT GENERATED STORED` | Hoisted from `token_usage->>'cache_creation_input_tokens'` |
| `cache_read_input_tokens` | `BIGINT GENERATED STORED` | Hoisted from `token_usage->>'cache_read_input_tokens'` |
| `stop_reason_id` | `BIGINT NULL` | FK → `responses.stop_reasons(id)` |
| `stop_details` | `JSONB NULL` | Refusal-category object when `stop_reason='refusal'`; NULL otherwise |
| `completed_at` | `TIMESTAMPTZ NOT NULL` | Stream termination wall clock |
| `persisted_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When row was written |

An answer of several model passes (the API runs a server-side tool such as the advisor inside it) has the
sum of its passes in these columns, which is what cost is worked out from, and each pass in
`token_usage->'iterations'`. `responses.first_pass(token_usage)` and `responses.last_pass(token_usage)`
return the usage of its first and last `message` pass (the whole usage when there are no passes), and
`responses.context_tokens(token_usage)` is the size of its context: the input, cache read and cache written
of the last pass. `runtime.model_call_facts.context_tokens` uses it (`20261231229310`, #1005).

**Indexes:**
- `idx_request_responses_request_id`: `request_id` (BTree)
- `idx_request_responses_completed_at`: `completed_at` BRIN
- `idx_responses_completed_at`: `completed_at` (BTree, `20261120160000`) — the unscoped `find_text` response scan reads the responses that completed in its window; heap pages are reused, so the BRIN index cannot narrow a recent range
- `idx_request_responses_stop_reason`: `stop_reason_id WHERE NOT NULL` (BTree partial)
- `idx_request_responses_upstream_request_id`: `upstream_request_id WHERE NOT NULL` (BTree partial)
- `idx_responses_upstream_message_id`: `upstream_message_id INCLUDE (request_id) WHERE NOT NULL` (BTree partial) — resolves a body's `thread.previous_message_id` to the request that answered it

---

### `responses.statuses` (vocab)

Baseline lookup of HTTP status codes; the primary key is the code itself. FK target of
`responses.responses.response_status`. `20260721030000_missing_fk_indexes.sql` deliberately leaves
that FK unindexed: the 71 rows are never deleted.

| Column | Type | Purpose |
|---|---|---|
| `id` | `SMALLINT` | Primary key; the status code |
| `reason` | `TEXT NOT NULL` | Reason phrase |

**Constraints:**
- `response_statuses_code_range`: `id >= 100 AND id <= 599`

Seeded (71 rows): 100 Continue, 101 Switching Protocols, 102 Processing, 103 Early Hints, 200 OK,
201 Created, 202 Accepted, 203 Non-Authoritative Information, 204 No Content, 205 Reset Content,
206 Partial Content, 207 Multi-Status, 208 Already Reported, 226 IM Used, 300 Multiple Choices,
301 Moved Permanently, 302 Found, 303 See Other, 304 Not Modified, 305 Use Proxy,
307 Temporary Redirect, 308 Permanent Redirect, 400 Bad Request, 401 Unauthorized,
402 Payment Required, 403 Forbidden, 404 Not Found, 405 Method Not Allowed, 406 Not Acceptable,
407 Proxy Authentication Required, 408 Request Timeout, 409 Conflict, 410 Gone,
411 Length Required, 412 Precondition Failed, 413 Content Too Large, 414 URI Too Long,
415 Unsupported Media Type, 416 Range Not Satisfiable, 417 Expectation Failed, 418 I'm a teapot,
421 Misdirected Request, 422 Unprocessable Content, 423 Locked, 424 Failed Dependency,
425 Too Early, 426 Upgrade Required, 428 Precondition Required, 429 Too Many Requests,
431 Request Header Fields Too Large, 451 Unavailable For Legal Reasons,
500 Internal Server Error, 501 Not Implemented, 502 Bad Gateway, 503 Service Unavailable,
504 Gateway Timeout, 505 HTTP Version Not Supported, 506 Variant Also Negotiates,
507 Insufficient Storage, 508 Loop Detected, 510 Not Extended,
511 Network Authentication Required, 520 Web Server Returned an Unknown Error,
521 Web Server Is Down, 522 Connection Timed Out, 523 Origin Is Unreachable,
524 A Timeout Occurred, 525 SSL Handshake Failed, 526 Invalid SSL Certificate,
527 Railgun Error, 529 Site Overloaded.

---

### `responses.stop_reasons` (vocab)

Baseline lookup of the API's `stop_reason` values. FK target of `responses.responses.stop_reason_id`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Stop reason |

Seeded: `end_turn` (1), `max_tokens` (2), `stop_sequence` (3), `tool_use` (4), `pause_turn` (5),
`error` (6), `refusal` (7).

---



### `responses.errors`

One row per response-phase error (upstream or mid-stream failure). Full error text, never truncated. Mirrors
`requests.errors`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `response_id` | `BIGINT NOT NULL` | FK → `responses.responses(id)` ON DELETE CASCADE |
| `message` | `TEXT NOT NULL` | Full error text |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_response_errors_response_id`: `response_id` (BTree)

---

### `responses.stream_blocks`

Added in migration `20260625000007_stream_blocks.sql`, superseding `responses.stream_chunks` (dropped in the
same migration; the verbatim per-delta record was discarded, operator-approved). One row per **assembled
content block** rather than per raw SSE delta: consecutive same-type deltas are coalesced into a single block
row at capture time. `content` carries the full block text — the text for `text` blocks, the thinking text
for `thinking` blocks, empty string for `tool_use` blocks (whose data lives in `tools.uses`, joined via
`wire_tool_use_id`). Reconstructed via `STRING_AGG(content ORDER BY request_id, seq_ord)`, mirroring the
old per-delta reconstruction.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `block_type_id` | `BIGINT NOT NULL` | FK → `responses.stream_block_types(id)`: `text`(1) \| `thinking`(2) \| `tool_use`(3) |
| `seq_ord` | `INTEGER NOT NULL` | 0-based block order within the request (CHECK >= 0) |
| `content` | `TEXT NOT NULL` | Full block text; never truncated. Empty string for `tool_use` blocks |
| `phase` | `TEXT NULL` | What the model called this message when it sent it: `commentary`, `final_answer` or a later name. NULL when it named none, as Claude does. `memory.turn_closings` leaves commentary out of the final answer |
| `signature` | `TEXT NULL` | Thinking-block signature, captured going forward; NULL for text/tool_use blocks and for historical thinking blocks migrated from the per-delta record |
| `wire_tool_use_id` | `TEXT NULL` | For `tool_use` blocks: the provider's verbatim tool_use id, joined against `tools.uses.wire_tool_use_id` for name/input. NULL otherwise (`stream_blocks_wire_id_only_tool_use` CHECK) |
| `content_sha256` | `TEXT NOT NULL` | SHA-256 fingerprint of `content` for integrity/display only; never indexed, never joined/matched |
| `arrived_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Block completion time |
| `byte_size` | `INTEGER NOT NULL` | Byte length of `content` (CHECK >= 0) |

**Constraints:**
- `stream_blocks_byte_size_nonneg`: CHECK `byte_size >= 0`
- `stream_blocks_seq_ord_nonneg`: CHECK `seq_ord >= 0`
- `stream_blocks_content_sha256_is_64_hex`: CHECK `content_sha256 ~ '^[0-9a-f]{64}$'`
- `stream_blocks_wire_id_only_tool_use`: CHECK `block_type_id = 3 OR wire_tool_use_id IS NULL`
- `uq_stream_blocks_request_seq`: UNIQUE `(request_id, seq_ord)` — write-once idempotency, no sha needed

**Indexes:**
- `idx_response_stream_blocks_request_id`: `request_id` (BTree)
- `idx_response_stream_blocks_session_id`: `session_id` (BTree)
- `idx_response_stream_blocks_block_type_id`: `block_type_id` (BTree)
- `idx_response_stream_blocks_request_type_seq`: `(request_id, block_type_id, seq_ord)` (BTree) — covering index for the per-request, type-filtered, ordered block read
- `idx_response_stream_blocks_arrived_at`: `arrived_at` BRIN

---

### `responses.stream_block_types` (vocab)

Added by `20260625000007_stream_blocks.sql`. Closed lookup of assembled content-block kinds for
`responses.stream_blocks.block_type_id`; mirrors the CHECK/FK pattern of the legacy
`responses.stream_delta_types`, whose `input_json` delta kind folds into the `tool_use` block kind.
Joined by name wherever a turn's text is assembled (`store/persistence/assemble/`,
`turn_facts/text_facts.sql`, `turn_lifecycle/materialize.sql`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Block kind |

**Constraints:**
- `stream_block_types_code_known`: `code IN ('text', 'thinking', 'tool_use')`

Seeded: `text` (1), `thinking` (2), `tool_use` (3).

---


## Domain: `tools`

### `tools.definitions`

Content-addressed tool-definition store — mirrors `messages.messages` + `requests.messages`: one row per
DISTINCT `tools[]` entry, stored EXACTLY as received on the wire (key order, formatting, and
`cache_control` if present all preserved — no canonicalisation), bridged from
`requests.tools.definition_id`. Exists so a tool's JSON schema survives even if `request_body` is ever
dropped — `requests.tools` alone records only the declared name.

No canonicalisation is deliberate: measured (500 sampled requests, 37,029 tool declarations, 2026-07-21)
that hashing the raw wire bytes and hashing a sorted-keys/`cache_control`-stripped form produce the
IDENTICAL 682 distinct definitions at the identical 1.84 MB — normalising bought zero extra dedup and would
have cost byte-exact reconstruction of `request_body`'s `tools[]`. `cache_control` itself appeared on 0 of
the sampled declarations. Full reasoning: `crates/mike-base/src/store/persistence/tools.rs`'s module doc
comment.

`body` is `BYTEA`, not `JSONB` — `jsonb` normalises key order and whitespace on ingest (verified live:
`'{"role":"user","zz":1,"aa":2}'::jsonb` reads back as `{"aa": 2, "zz": 1, "role": "user"}`), so a `jsonb`
column cannot hold a wire form regardless of what bytes are sent to it. Query with
`convert_from(body, 'UTF8')::jsonb` when JSON access is wanted; the stored bytes stay authoritative.

`definition_sha256` carries NO index or UNIQUE constraint (`.claude/rules/rust-database-reliability.md`'s hard ban on
indexing sha columns). Unlike `messages.messages` (millions of rows), this table stays small — 1,167
distinct definitions measured across 87,904 declared-tool rows in a 1% sample — so the write path
(`tools::write_request_tools`, `crates/mike-base/src/store/persistence/tools.rs`) dedups with a plain `WHERE
definition_sha256 = ANY($1)` scan of the whole table instead. Dedup is GLOBAL across every session (not
scoped to one session lineage the way messages are), since the same builtin tool definitions repeat across
unrelated sessions.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `definition_sha256` | `TEXT NOT NULL` | Lowercase-hex SHA-256 of the tool's own wire bytes, unmodified — content-addressed key, deliberately unindexed |
| `tool_name` | `TEXT NOT NULL` | Declared tool name at first capture |
| `body` | `BYTEA NOT NULL` | Full tool definition exactly as received on the wire (description, input_schema, …) — not `jsonb`, see above |
| `byte_size` | `INTEGER NOT NULL` | Wire byte length (CHECK >= 0) |
| `first_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When this definition was first captured |
| `last_seen` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Refreshed whenever `write_request_tools` matches this definition again |

**Indexes:**
- `idx_tools_definitions_last_seen`: `last_seen DESC` (BTree)
- `idx_tools_definitions_tool_name`: `tool_name` (BTree)

---

### `tools.uses`

One row per tool-use block **emitted by the model** (write-as-you-go from the response SSE stream).
`wire_tool_use_id` (the provider-assigned `toolu_...` identifier) is the UNIQUE natural key; `id` is the
surrogate PK and the FK target for children (`tools.results`, `agents.dispatches`).

`file_path` and `operation` are resolved at capture time by the Rust tool_name→path-field registry; they
are NOT generated columns or triggers. This keeps the path extraction logic evolvable without a migration.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `wire_tool_use_id` | `TEXT NOT NULL UNIQUE` | Provider-assigned tool_use id (e.g. `toolu_...`) |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE — denormalized from the carrying request for session-scoped scans without a join |
| `ord` | `INTEGER NOT NULL` | 0-based call order within the request |
| `tool_name` | `TEXT NOT NULL` | Tool name verbatim (e.g. `Bash`, `Read`, `Write`, `Agent`) |
| `input` | `JSONB NULL` | Full wire input payload; NULL when model emitted empty input |
| `file_path` | `TEXT NULL` | Touched path, resolved at capture time; NULL for non-path-bearing tools |
| `operation` | `TEXT NULL` | Operation label (e.g. `read`/`write`/`edit`), resolved at capture time |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Capture timestamp |

**Constraints:**
- `uq_tool_uses_wire_tool_use_id`: UNIQUE(`wire_tool_use_id`)
- `uq_tool_uses_request_ord`: UNIQUE(`request_id, ord`)

**Indexes:**
- `idx_tool_uses_request_id`: `request_id` (BTree)
- `idx_tool_uses_session_created_ord`: `(session_id, created_at, ord)` (BTree) — session-scoped, `created_at`-ordered tool-use reads (`list_session_tool_uses`); the composite's prefix makes a standalone `session_id` index redundant, so none exists
- `idx_tool_uses_name`: `tool_name` (BTree)
- `idx_tool_uses_file_path`: `file_path WHERE NOT NULL` (BTree partial) — file-touch queries
- `idx_tool_uses_bash_command_trgm`: GIN trgm on `(input->>'command') WHERE tool_name='Bash'` — command search

**Trigger:** `trg_tool_uses_checkout_edits` — AFTER INSERT of an `Edit`, `Write`, `MultiEdit` or `NotebookEdit` call whose `file_path` starts with `/`; NOTIFY `proxy.row_changed`, table `checkout_edits`, constant payload (`20261123120000`). The change-record supervisor waits for it, since such an edit can add a folder to the checkouts it watches. A conflicting insert (`ON CONFLICT DO NOTHING`) sends nothing.

---

### `tools.results`

One row per `tool_result` block in a follow-up request. `tool_use_id` is resolved at write time by joining
the wire id against `tools.uses.wire_tool_use_id`; a result whose tool_use was never captured is silently
dropped. `content` carries the full tool result — string or array of typed blocks — never truncated.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `tool_use_id` | `BIGINT NOT NULL` | FK → `tools.uses(id)` ON DELETE CASCADE |
| `ord` | `INTEGER NOT NULL` | 0-based order within the request |
| `is_error` | `BOOLEAN NOT NULL` | Whether the tool returned an error |
| `content` | `JSONB NOT NULL` | Full tool result content (string or typed-block array) |
| `content_sha256` | `TEXT NOT NULL` | 64-char hex SHA-256 of content bytes |
| `content_bytes` | `BIGINT NOT NULL` | Byte length of content |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_tool_results_request_id`: `request_id` (BTree)
- `idx_tool_results_errors`: `request_id WHERE is_error` (BTree partial)
- `idx_tool_results_tool_use_id`: `tool_use_id` (BTree)

---

### `tools.uses_v`

Added in migration `20260610000004_capture_inspection_views.sql`. `tools.uses` with request/session/project
context resolved, so ad-hoc inspection queries stop re-deriving the same joins by hand.

Columns: `id`, `wire_tool_use_id`, `request_id`, `ord`, `tool_name`, `input`, `command` (`input->>'command'`),
`file_path`, `operation`, `created_at`, `request_created_at`, `session_uuid`, `project_path`, `is_subagent`,
`persona_text`.

`is_subagent`/`persona_text` are sourced via LEFT JOIN to `requests.request_bodies_v` — NULL when the owning
request carries no captured body (honest "unknown", not false), rather than a JOIN that silently drops the
tool-use row.

---

## Domain: `agents`

### `agents.sources` (vocab)

Seeded: `observed` (1), `file_backed` (2), `dynamic` (3), `builtin` (4).

### `agents.agents`

One row per named agent persona. `id` is the bigint PK and the addressing key used by persistence and the API;
`uuid` is stored data, not an addressing key or a stable cross-database identity for migration-seeded agents.
Resync resolves agents by `LOWER(name)` and only carries `uuid` through when it inserts a genuinely new row.
Migration `20260722010000_consolidate_agent_aliases.sql` makes this table the sole owner of agent identity:
full persona strings live in `persona_aliases`, while alternate name spellings live in `name_variants`.
It rolls the former `agents.aliases` rows into the matching array by kind, preserves any value from the
legacy singular `alias` column as a name variant, drops that child table, and removes the unused `alias`,
`frontmatter*`, and `skills` columns.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stored UUID copied by resync for genuinely new rows; not used to address agents |
| `name` | `TEXT NOT NULL` | Agent name |
| `persona_aliases` | `TEXT[] NOT NULL DEFAULT '{}'::text[]` | Full persona strings that identify this canonical agent; store resolution is case-insensitive |
| `name_variants` | `TEXT[] NOT NULL DEFAULT '{}'::text[]` | Alternate names for this canonical agent, kept distinct from free-text persona strings; store resolution is case-insensitive |
| `definition_path` | `TEXT NULL` | Where the agent is defined on disk |
| `description` | `TEXT NULL` | Operator-facing notes |
| `source_id` | `BIGINT NOT NULL DEFAULT 1` | FK → `agents.sources(id)` |
| `location_uuid` | `UUID NULL` | FK → `projects.locations(location_uuid)` ON DELETE SET NULL. The deepest location on the scanning machine that holds the folder the agents scanner (`agents/scanner/mod.rs`) found the file in; NULL for `~/.claude/agents` (`20261216120003_agents_location.sql`, #645) |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Constraints:**
- `agents_persona_aliases_no_null`: CHECK `array_position(persona_aliases, NULL) IS NULL`
- `agents_name_variants_no_null`: CHECK `array_position(name_variants, NULL) IS NULL`

**Indexes:**
- `idx_agents_source`: `source_id` (BTree)
- `idx_agents_name`: `name` (BTree)

Both arrays must exist and may be empty; their checks prohibit NULL array elements. The persistence layer can
flatten them for existing API consumers as `{alias, agent_id, kind}` rows, assigning `kind='persona'` to
`persona_aliases` elements and `kind='name_variant'` to `name_variants` elements. The API can therefore preserve
alias kind without restoring a secondary aliases table.

---

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `alias` |  |
| `frontmatter` |  |
| `frontmatter_name` |  |
| `frontmatter_description` |  |
| `frontmatter_model` |  |
| `frontmatter_skills` |  |
| `skills` |  |

### `agents.dispatches`

One row per `Agent` tool-use. A typed extension of `tools.uses` for the Agent tool family. `ON DELETE RESTRICT`
on `agent_id` prevents retiring an agent from silently deleting dispatch history.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `tool_use_id` | `BIGINT NOT NULL` | FK → `tools.uses(id)` ON DELETE CASCADE |
| `agent_id` | `BIGINT NOT NULL` | FK → `agents.agents(id)` ON DELETE RESTRICT |
| `worker_producer_id` | `TEXT NULL` | The `agentId` the Agent tool result names; equals the worker requests' `claude_code_agent_id` |

**Indexes:**
- `idx_agent_dispatches_agent_id`: `agent_id` (BTree)
- `idx_agent_dispatches_worker_producer_id`: `worker_producer_id WHERE NOT NULL` (BTree partial, `20261205060200`)

**View `agents.instance_dispatch_pairs`** (`20261205060201`, #636): each Agent dispatch with the `subagent` instance whose
first request's `claude_code_agent_id` equals its `worker_producer_id` (the oldest instance when an agent id has several);
columns `session_id`, `dispatch_id`, `agent_id`, `instance_id`. Filter by `session_id`.

---

### `agents.instances`

Tracks the lifecycle of each spawned sub-agent. One row is created when a `subagent` or `workflow_subagent`
request arrives with no instance to reuse, and is linked to the Agent dispatch whose `worker_producer_id` equals its first request's
`claude_code_agent_id`, at creation or by the post-turn job (#636). Migration `20261205060202` re-paired instances that
had been paired by row order and removed the stand-in instances (no first request, no requests) that lost their dispatch. `first_request_id` is a real FK ON DELETE SET NULL (not a soft reference).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `dispatch_id` | `BIGINT NULL` | FK → `agents.dispatches(id)` ON DELETE CASCADE. NULL until the worker's agent id is matched to a dispatch; always NULL for `workflow_subagent` |
| `agent_id` | `BIGINT NULL` | FK → `agents.agents(id)` ON DELETE SET NULL |
| `subagent_persona` | `TEXT NULL` | Persona string from the first request |
| `first_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL |
| `started_at` | `TIMESTAMPTZ NULL` | Timestamp of the first request |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_agent_instances_session_id`: `session_id` (BTree)
- `idx_agent_instances_agent_id`: `agent_id` (BTree)
- `agent_instances_session_persona_idx`: `(session_id, subagent_persona) WHERE NOT NULL` (BTree partial)

---

### `agents.work_items`

Added by `20260923130000_work_items.sql`. One row per background job a session launched through
Claude Code — a `run_in_background` Bash command or an async Agent — recognised on the wire from the
launching tool result (`work_items/parse.rs`: the "Command running in background with ID:" and
"Async agent launched successfully." texts) and closed by the `<task-notification>` block a later
request carries. Written inside the request-capture transaction by
`store/persistence/work_items.rs` (`record_from_request_guarded`, which also applies earlier
notifications a request body still carries for items whose finish was missed); the work-registry
worker closes a still-running job from the last line of its output file
(`work_items_reconcile.rs::close_job_from_its_output`), and
`POST /api/sessions/{id}/work-items/backfill` replays a session's requests. Read by the work-registry worker's ledger (`work_registry_worker.rs`,
`work_items/ledger.rs`, `work_items_ledger_rows.sql`), the dossier (`dossier_entries/backing_items.sql`,
`promise_close.sql`), steering facts (`steering_facts/backing.sql`), turn facts
(`turn_facts/checks_load.sql`) and the fleet (`fleet/background_ends.sql`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `wire_tool_use_id` | `TEXT NOT NULL` | The `tool_use` id of the launching call; UNIQUE |
| `kind` | `TEXT NOT NULL` | CHECK `IN ('bash', 'agent')` |
| `task_id` | `TEXT NOT NULL` | Claude Code's id for the job (the background command id or the agent id) |
| `output_path` | `TEXT NULL` | The file the job's output is written to, from the launch text |
| `owner_agent_id` | `TEXT NULL` | `x-claude-code-agent-id` of the sub-agent whose request launched it; NULL for the main thread |
| `description` | `TEXT NULL` | |
| `launched_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request that carried the launch result |
| `launched_at` | `TIMESTAMPTZ NOT NULL` | |
| `state` | `TEXT NOT NULL DEFAULT 'running'` | CHECK `IN ('running', 'completed', 'failed', 'killed', 'unknown')`; `completed` with a non-zero exit code is stored as `failed` |
| `finished_at` | `TIMESTAMPTZ NULL` | |
| `finished_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request that carried the task notification |
| `notified_agent_id` | `TEXT NULL` | `x-claude-code-agent-id` of the request that carried the notification |
| `exit_code` | `INTEGER NULL` | From the notification |
| `summary` | `TEXT NULL` | From the notification |

**Constraints:**
- `uq_work_items_wire_tool_use_id`: UNIQUE `(wire_tool_use_id)`

**Indexes:**
- `idx_work_items_session_launched`: `(session_id, launched_at)` (BTree)
- `idx_work_items_task_id`: `task_id` (BTree)
- `idx_work_items_running`: `session_id WHERE state = 'running'` (BTree partial)
- `idx_work_items_process_startup_session`: `agents.process_startup_session(output_path) WHERE` not null (BTree partial) — the sessions one process has run, by the session id in the folder of their background tasks (`20261231221000_search_events_keep_the_callers_id.sql`, #831)

---

### `agents.work_item_attention`

Added by `20260923200000_work_item_attention.sql`. A raise-once ledger of the conditions the
work-registry worker finds in a session's work ledger (`work_items/attention.rs::assess`): kinds
`agent_silent` and `landed_polling`, each with the agent id as its subject, so a session hears
about one agent once. Rows of the retired kinds `result_lost`, `stalled_wait` and
`main_idle_with_open_work` (raised until 2026-12-08) stay as history: Claude Code itself wakes
the main thread when a background job ends and resumes the subagent that owns it, so those kinds
contradicted what the session was told and woke sessions that were waiting correctly. One
row per `(session, kind, subject)`, upserted by `work_item_attention_record.sql`; the worker
(`work_registry_worker/delivery.rs`) mails the session once through the mailbox, retrying with
exponential backoff up to six attempts (`20261007100100_work_item_attention_delivery_attempts.sql`),
and settles the row with a disposition (`20261007100300_work_item_attention_disposition.sql`):
`delivered` once mailed, `stale` when older than the delivery window, `resolved` when no longer
true on the rescan before delivery, `given_up` when the attempts run out. `eval.alarms` copies the
same raise-once idea.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `kind` | `TEXT NOT NULL` | Attention kind (open set, see above) |
| `subject` | `TEXT NOT NULL` | The work item or agent the finding is about |
| `since` | `TIMESTAMPTZ NOT NULL` | When the condition began |
| `message` | `TEXT NOT NULL` | The text mailed to the session |
| `first_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `delivered_message_uuid` | `UUID NULL` | `mailbox.messages.message_uuid` of the delivery (soft reference, no FK) |
| `delivery_attempts` | `INTEGER NOT NULL DEFAULT 0` | Mail attempts so far |
| `last_delivery_attempt_at` | `TIMESTAMPTZ NULL` | |
| `disposition` | `TEXT NOT NULL DEFAULT 'pending'` | CHECK `IN ('pending', 'delivered', 'stale', 'resolved', 'given_up')` |
| `disposition_reason` | `TEXT NULL` | `mailed`, or why the row was settled without delivery |
| `disposition_at` | `TIMESTAMPTZ NULL` | |

**Constraints:**
- `uq_work_item_attention`: UNIQUE `(session_id, kind, subject)`

**Indexes:**
- `idx_work_item_attention_session_seen`: `(session_id, first_seen_at)` (BTree)

---



## Domain: `overrides`

`system_prompt_id` is the join to captured requests, and it holds the lowest registry id for a
prompt's sha. Migration `20261103140000_overrides_point_at_canonical_system_prompt.sql` repaired
older rows that pointed at a later duplicate.

### `overrides.modes` (vocab)

Seeded: `observe` (1), `template` (2), `replace` (3).

### `overrides.sources` (vocab)

Seeded: `manual` (1), `filter` (2).

### `overrides.overrides`

Operator-authored rewrites of captured system prompts (was `prompt_compositions`). `uuid` is the stable
surrogate for deep-links; `mode_id` and `source_id` are FK lookups.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate for deep-links |
| `prompt_sha256` | `TEXT NOT NULL` | Content-address matching `system_prompts.system_prompts.prompt_sha256` |
| `agent_id` | `BIGINT NULL` | FK → `agents.agents(id)` ON DELETE SET NULL |
| `filter_rule_id` | `BIGINT NULL` | FK → `rules.rules(id)` ON DELETE CASCADE; populated for `source='filter'` rows |
| `system_prompt_id` | `BIGINT NOT NULL` | FK → `system_prompts.system_prompts(id)` |
| `agent_name` | `TEXT NULL` | Denormalized cache of `agents.agents.name` |
| `agent_definition_path` | `TEXT NULL` | Where the agent is defined on disk |
| `label` | `TEXT NOT NULL` | Operator-facing label |
| `blocks` | `JSONB NOT NULL` | Operator-authored block array |
| `mode_id` | `BIGINT NOT NULL DEFAULT 1` | FK → `overrides.modes(id)` |
| `notes` | `TEXT NULL` | Free-form operator notes |
| `version` | `BIGINT NOT NULL DEFAULT 1` | Monotonic per-row version counter; bumped on PATCH |
| `source_id` | `BIGINT NOT NULL DEFAULT 1` | FK → `overrides.sources(id)` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_overrides_agent_id`: `agent_id` (BTree)
- `idx_overrides_filter_rule_id`: `filter_rule_id` (BTree)
- `idx_overrides_sysprompt_id`: `system_prompt_id` (BTree)
- `idx_overrides_agent_name`: `agent_name WHERE NOT NULL` (BTree partial)
- `idx_overrides_prompt_sha256`: `prompt_sha256` (BTree)

**Trigger:** `trg_prompt_compositions_row_changed` — on `overrides.overrides`; NOTIFY `proxy.row_changed`

---

### `overrides.revisions`

History table for `overrides.overrides`. Every successful INSERT or PATCH writes a snapshot row here.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate |
| `override_id` | `BIGINT NOT NULL` | FK → `overrides.overrides(id)` ON DELETE CASCADE |
| `version` | `BIGINT NOT NULL` | Version counter |
| `label` | `TEXT NOT NULL` | Snapshot of label at this version |
| `blocks` | `JSONB NOT NULL` | Snapshot of blocks at this version |
| `mode_id` | `BIGINT NOT NULL` | FK → `overrides.modes(id)` |
| `notes` | `TEXT NULL` | Snapshot of notes |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_override_revisions_override_id`: `override_id` (BTree)

---

## Domain: `memory`

### Vocabulary tables

| Table | Seeded values |
|---|---|
| `memory.turn_outcomes` | `unknown`(1) `accepted`(2) `corrected`(3) `abandoned`(4) `shipped`(5) |
| `memory.chunk_roles` | `prompt`(1) `assistant`(2) |
| `memory.lesson_kinds` | `correction`(1) `convention`(2) `warning`(3) `preference`(4) |
| `memory.lesson_sources` | `agent`(1) `operator`(2) `copilot`(3) `harvester`(4) `directive`(5) `judge`(6) `carry`(7) `worked_example`(sequence-assigned) |
| `memory.lesson_stages` | `raw`(1) `daily`(2) `long_term`(3) `archived`(4) |
| `memory.lesson_archived_reasons` | `duplicate`(1) `expired`(2) `trimmed`(3) `superseded`(4) `operator`(5) `rejected_by_operator`(6) `not_a_lesson`(7) |
| `memory.lesson_relation_kinds` | `supersedes`(1) `refines`(2) `recurs`(3) `contradicts`(4) |
| `memory.lesson_relation_methods` | `declared`(1) `artifact_reference`(2) `adjudicated`(3) `operator`(4) `write_time`(5) `rewritten`(6) |
| `memory.lesson_relation_statuses` | `proposed`(1) `confirmed`(2) `rejected`(3) `contested`(4) |
| `memory.consolidation_run_kinds` | `session`(1) `nightly`(2) `gc`(3) `upkeep`(4) `project_repair`(5) |
| `memory.consolidation_triggers` | `schedule`(1) `startup_catchup`(2) `manual`(3) |
| `memory.consolidation_run_statuses` | `running`(1) `completed`(2) `partial`(3) `failed`(4) |
| `memory.consolidation_action_kinds` | `promoted_to_daily`(1) `promoted_to_long_term`(2) `archived_duplicate`(3) `archived_trimmed`(4) `archived_expired`(5) `deleted_expired`(6) `evaluated`(7) `reattributed_project`(8) |
| `memory.consolidation_outcomes` | `applied`(1) `failed`(2) `skipped`(3) |
| `memory.consolidation_decided_by` | `embedding_distance`(1) `rank_order`(2) `expiry`(3) |
| `memory.lesson_injection_lanes` | `primary`(1) `subagent`(2) |

### `memory.operator_turns`

One row per Claude Code user prompt, spanning everything the model did between that prompt and the next
operator input.

**Two-state lifecycle:** `OPEN` (`closed_at IS NULL`) → `CLOSED` (`closed_at IS NOT NULL`).

**Aggregate cache columns** (`tool_call_count` … `final_assistant_text`) are materialized **once at
turn-close** by the Rust turn-classifier, computed in one pass from the normalized tables. They are NULL
while the turn is open. `operator_turn_aggregates_v` reads these cached columns for closed turns and
recomputes live only for the one open turn.

`outcome_id` is a FK lookup; old `outcome TEXT` + CHECK replaced.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `start_request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `end_request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `outcome_evidence_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL |
| `outcome_id` | `BIGINT NOT NULL DEFAULT 1` | FK → `memory.turn_outcomes(id)` |
| `classified_at` | `TIMESTAMPTZ NULL` | When outcome was assigned |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `closed_at` | `TIMESTAMPTZ NULL` | NULL = OPEN; NOT NULL = CLOSED; write-once after close |
| `embedded_at` | `TIMESTAMPTZ NULL` | Set by embed worker when chunks have been written |
| `tool_call_count` | `BIGINT NULL` | Materialized at close; NULL while open |
| `tool_error_count` | `BIGINT NULL` | Materialized at close; NULL while open |
| `weasel_findings_count` | `BIGINT NULL` | Materialized at close; NULL while open |
| `total_input_tokens` | `BIGINT NULL` | Materialized at close; NULL while open |
| `total_output_tokens` | `BIGINT NULL` | Materialized at close; NULL while open |
| `tools_used` | `TEXT[] NULL` | Materialized at close; NULL while open |
| `agents_dispatched` | `TEXT[] NULL` | Materialized at close; NULL while open |
| `files_touched` | `TEXT[] NULL` | Materialized at close; NULL while open |
| `final_assistant_text` | `TEXT NULL` | Concatenated assistant text for the turn; materialized at close |
| `user_prompt` | `TEXT NULL` | User prompt that opened this turn; written at turn-open |
| `judge_model` | `TEXT NULL` | OpenRouter model id that produced the judge verdict; NULL until the judge worker processes this turn |
| `judge_rubric_version` | `TEXT NULL` | Rubric version string used by the judge worker; NULL until judged. Used to re-queue turns when the rubric changes |
| `subject_command` | `TEXT NULL` | Slash-command/skill that opened the turn, parsed from the opening `user_prompt`; NULL when the opening prompt is not a command invocation. Set with `subject_agent` in the INSERT that opens the turn (`open_new_turn`, `open_replacement_turn`) |
| `subject_agent` | `TEXT NULL` | Agent persona active for the turn — the opening request's `subagent_persona`, defaulting to `main` |
| `skills_used` | `TEXT[] NULL` | Distinct skill names invoked mid-turn via the `Skill` tool; materialized at close, mirrors `agents_dispatched` |
| `opened_by` | `TEXT NULL` | CHECK `operator`, `launcher`, `machine`, `agent`. `operator`: a person typed the prompt that opened the row. `launcher` (migration `20261231212003`): the program that runs the session wrote it, such as TemeT, temet-work, a print run or one of mike's jobs (`docs/ARCHITECTURE.md`, "Who wrote a prompt"). `machine`: an in-lane machine event (hook feedback, teammate message, system notification, loop wakeup) opened it. `agent`: a historical row opened by a request that carried an agent id, written only by `mike origin-backfill`. The same command opens the turns of typed prompts that never got one, with `created_at` set to when the prompt was typed. NULL on rows created before migration `20260924100000`; readers treat NULL as operator |
| `search_tsv` | `TSVECTOR NULL` | `GENERATED ALWAYS AS (to_tsvector('english', coalesce(user_prompt,'') \|\| ' ' \|\| coalesce(final_assistant_text,''))) STORED`; backs `idx_operator_turns_search_tsv` full-text search |

`judge_model`/`judge_rubric_version` (migration `20260625000001_judge_labeling.sql`) are the judge worker's
reproducibility metadata for the periodic sweep over closed, `unknown`-outcome turns — set atomically with
`outcome_id` so a partial update cannot leave them inconsistent. Distinct from the
`session_judges` domain below: this pair labels one *turn*; `session_judges.verdicts` scores a whole
*session*.

**Indexes:**
- `idx_operator_turns_project`: `(project_id, created_at DESC)` (BTree)
- `idx_operator_turns_outcome_created`: `(outcome_id, created_at DESC)` (BTree)
- `idx_operator_turns_start_request_id`: `start_request_id` (BTree)
- `idx_operator_turns_end_request_id`: `end_request_id` (BTree)
- `idx_operator_turns_evidence_request_id`: `outcome_evidence_request_id` (BTree)
- `idx_operator_turns_unjudged`: `closed_at WHERE outcome_id = 1 AND closed_at IS NOT NULL` (BTree partial) — judge worker's claim sweep, oldest first
- `idx_operator_turns_session_id`: `(session_id, created_at DESC)` (BTree)
- `idx_operator_turns_subject_command`: `subject_command` (BTree)
- `idx_operator_turns_subject_agent`: `subject_agent` (BTree)
- `idx_operator_turns_embed_queue`: `closed_at WHERE closed_at IS NOT NULL AND embedded_at IS NULL AND (opened_by IS NULL OR opened_by = 'operator')` (BTree partial) — embed queue and its count
- `idx_operator_turns_open`: `session_id WHERE closed_at IS NULL` (BTree partial) — open turns
- `idx_operator_turns_transient_backoff`: `judge_next_attempt_at WHERE judge_failure_reason = 'transient_exhausted'` (BTree partial)
- `operator_turns_judge_queue_idx`: `(closed_at, id) WHERE judge_queued_at IS NOT NULL` (BTree partial) — the live judge claim and backlog count start here; `judge_queued_at` is set by the turn-facts upsert when a turn becomes judge-eligible and cleared when a matching live verdict lands or the turn fails permanently
- `idx_operator_turns_closed_at`: `closed_at WHERE closed_at IS NOT NULL` (BTree partial) — live judge window
- `idx_operator_turns_search_tsv`: `search_tsv` (GIN) — full-text search
- `idx_operator_turns_project_search_tsv`: `(project_id, search_tsv)` (GIN, `btree_gin`): one project's turns matching a word, for the knowledge search

---

Migration `20260925000300_turn_outcome_projection.sql` adds the projection columns, all nullable and written only by `project_turn_outcomes`:

| Column | Type | Meaning |
|---|---|---|
| `reaction` | `TEXT` | `corrected`, `redirected`, `accepted`, `no_response`, `unclear` |
| `delivery` | `TEXT` | `shipped`, `delivered`, `partial`, `none`, `question`, `not_applicable` |
| `live_verdict_id` | `BIGINT` FK `memory.turn_verdicts(id)` `ON DELETE SET NULL` | the live verdict the label came from; NULL for an operator label or no verdict |
| `outcome_source` | `TEXT` | `judge`; `review`, a label set on the review page, where nobody can show who set it; `operator`, the operator's answer to a blind check while its proof stands; `frustration_close`; `no_verdict`; NULL = never projected (a legacy label, or a turn still waiting) |
| `outcome_projection_version` | `SMALLINT` | the mapping version that last wrote the row |
| `outcome_projected_at` | `TIMESTAMPTZ` | when the projection last changed the row |

### `memory.interjections`

Added in `20261231212500_interjections.sql` (#697). One row per prompt a person typed into a session a program
started, other than the session's first; the rule is `session_state::interjection` in `mike-base`. Written by
the steering intake step and by `mike interjections-backfill`; the dossier builder's worker fills a missing kind
once an hour for the last three days (#1050). `/api/interjections`, `/api/interjections/weekly` and the lesson
proposer read them through `memory.interjection_kinds_v`. The launcher and what the session was for are read from
`sessions.sessions`, and the turn from `memory.operator_turns.start_request_id`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `request_id` | `BIGINT NOT NULL UNIQUE` | FK → `requests.requests(id)` ON DELETE CASCADE; the request that carried the prompt |
| `text` | `TEXT NOT NULL` | The whole message |
| `kind` | `TEXT NULL` | CHECK `IN ('progress', 'push_to_finish', 'stage_correction', 'frustration', 'instruction', 'clarification')`; NULL until the correction classifier has answered |
| `probability` | `REAL NULL` | The classifier's probability for `kind`, CHECK between 0 and 1 |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the prompt was captured |
| `classified_at` | `TIMESTAMPTZ NULL` | When the kind was stored. CHECK `interjections_classified_check`: `kind`, `probability` and `classified_at` are all set or all NULL |

**Indexes:** `idx_interjections_created_at` on `created_at`; `idx_interjections_session_id` on `session_id`.

**`memory.interjection_kinds_v`** (`20270101006000_interjection_kinds.sql`, #719) gives each row with the kind in force: the operator's answer to a blind check about that message while its proof stands, else `kind`. `first_kind` is what the model said. `refuted_by` names the operator's words that say the message did not correct how a stage works. Nothing is overwritten, so taking a proof back brings the first kind back.

### `memory.ask_kind_rewrites`

Added in `20270101011220_send_backs_are_no_corrections.sql` (#719). One row per ask ledger entry whose kind a migration changed: `was_kind`, `was_kind_source` and `was_updated_at` as they were, `became_kind`, `became_kind_source` and `became_updated_at` as they were left, `reason` (`sent_by_a_program`, `set_on_the_review_page`), and `restored_at`. The words of the entry are not copied. **`memory.restore_ask_kinds(entries)`** gives the old kind back, to all entries or to those named, and leaves an entry alone that was changed since (`restored` is then false).

### `memory.reply_links`

Added in `20270101011230_reply_links.sql` (#719). One row per message a person sent into a session that already had a turn. Written by the dossier builder and its hourly pass (`mike-features/src/store/persistence/reply_links/`).

| Column | Type | Purpose |
|---|---|---|
| `message_id` | `BIGINT` | Primary key, FK → `requests.requests(id)` ON DELETE CASCADE; the request the message opened |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `later_turn_id`, `earlier_turn_id` | `BIGINT NULL` | FK → `memory.operator_turns(id)` ON DELETE SET NULL; the two exchanges the message can be about |
| `read_as` | `TEXT NULL` | What the text says: `the_later_exchange`, `the_earlier_exchange`, NULL when it quotes several older answers |
| `is_quoted` | `BOOLEAN NOT NULL` | Whether the message holds a line of an earlier answer |
| `open_because` | `TEXT NULL` | `typed_ahead` or `several_quotes`; NULL when the text settles it |
| `seconds_after` | `REAL NULL` | Seconds between the end of the session's last request and the message |
| `fitted_as` | `TEXT NULL` | What a fitted model says of an open link |
| `said_as`, `said_by_check` | `TEXT NULL`, `BIGINT NULL` | What the operator answered, and the FK → `decisions.blind_checks(id)` ON DELETE SET NULL; both NULL again when its proof no longer stands |
| `read_at`, `asked_at` | `TIMESTAMPTZ` | When the text was read, and when the decision was recorded for a blind check |
| `changed_at` | `TIMESTAMPTZ NULL` | When the link in force last became another than the order gives; facts built before it are built again |

**`memory.reply_links_v`** gives the link in force: `turn_id`, `says`, and `source` (`operator`, `fitted_model`, `quote`, `order`). `turn_id` is NULL when the message answers neither exchange, and when nobody can tell; `says` is then NULL too. While `is_open` holds, nothing takes the message for a reaction to the turn. **`memory.still_answers(message, turn)`** says whether a message is still linked to a turn, the link is not open, and a person wrote it. **`memory.live_corrections_v`** lists the corrections in force (`id` of the verdict, `operator_turn_id`, `message_id`, `projected`, `created_at`): the newest live verdict on a turn and its present reply, when it says `corrected` and the link is not open.

### `memory.lesson_withdrawals`

Added in `20270101006000_interjection_kinds.sql` (#719). One row per lesson that was archived with the reason `correction_withdrawn`, because the operator's own words refuted every correction it was made from. The lesson proposer writes it and puts the lesson back once the words no longer refute them all.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT` | Primary key, FK → `memory.lessons(id)` ON DELETE CASCADE |
| `stage_id` | `BIGINT NOT NULL` | FK → `memory.lesson_stages(id)`; the stage the lesson goes back to |
| `proof` | `TEXT NOT NULL` | `check:<id>/turn:<id>` identifies a blind review and the turn that answered it. One proof is stored here when several apply. |
| `withdrawn_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When it was taken out |
| `restored_at`, `restored_by` | `TIMESTAMPTZ NULL`, `TEXT NULL` | When it came back, and through whom: `mike`, or `person` for a restore by hand, which the next sweep notes. Both NULL while it is out (`20270101012200`) |

### `memory.lesson_refutations` and the view `memory.refuted_lesson_evidence_v`

Added in `20270101012200_overruled_refutations.sql` (#719). One row per piece of evidence and the words that took a lesson out for it: `evidence_id` (FK → `memory.lesson_proposal_evidence(id)`, cascades) and `proof` are the key, `lesson_id` the lesson taken out, `withdrawn_at` when, and `overruled_at` when a person's restore by hand was seen. Overruled words refute that evidence no more, for good: also after newer words took the lesson out, and when the evidence moved to a reworded, joined or newer lesson.

The view has the evidence that is refuted now, without overruled words. A lesson is taken out while all its evidence is in the view.

---

### `memory.operator_turn_legacy_labels`

One row per turn whose pre-projection label the projection overwrote: `turn_id` (PK, no FK so retention cannot erase it), `outcome_id`, `classified_at`, `judge_model`, `judge_rubric_version`, `rationale`, `unmet_ask`, `evidence_quality`, `judge_failure_reason`, `snapshot_at`. Written once per turn, in the projection statement, before its update.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `turn_id` | bigint PRIMARY KEY |
| `outcome_id` | bigint NOT NULL |
| `classified_at` | timestamptz NULL |
| `judge_model` | text NULL |
| `judge_rubric_version` | text NULL |
| `rationale` | text NULL |
| `unmet_ask` | text NULL |
| `evidence_quality` | text NULL |
| `judge_failure_reason` | text NULL: `permanent`, `transient_exhausted`, or `nothing_to_judge` (no final answer and no reply; a reply makes it eligible again) |
| `snapshot_at` | timestamptz NOT NULL DEFAULT now() |

### `eval.holdout_split(turn_id bigint, holdout_percent bigint)`

Added in migration `20261103100000_eval_holdout_split_fn.sql`. An immutable SQL function that
answers `holdout` or `dev` for a turn from a stable hash of its id, so a turn stays on one side of
a split between runs.

### `eval.rejudge_runs`

Every insert, update and delete publishes `proxy.row_changed` (table `rejudge_runs`, `20261120166400`), so both judge workers look for an active run again only after a run row changed.

The D9 history re-judge: `bundle_id`, `window_since`, `window_until`, `daily_call_cap`, `status` (`queued`, `running`, `done`, `cancelled`), `estimated_calls`, `estimated_usd`, `created_by`, and timestamps. A unique partial index allows one queued or running run. Progress and cost are read from `memory.turn_verdicts` at request time. A verdict counts only while its `next_genuine_request_id` is still the turn's. `created_by` is `catch_up` for a run the judge worker started itself.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `role` | text NOT NULL DEFAULT 'turn_judge' CHECK (role IN ('turn_judge')) |
| `bundle_id` | bigint NOT NULL |
| `window_since` | timestamptz NOT NULL |
| `window_until` | timestamptz NOT NULL |
| `daily_call_cap` | integer NOT NULL CHECK (daily_call_cap >= 1) |
| `status` | text NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'running', 'done', 'cancelled')) |
| `estimated_calls` | integer NOT NULL CHECK (estimated_calls >= 0) |
| `estimated_usd` | double precision NULL |
| `created_by` | text NOT NULL |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `started_at` | timestamptz NULL |
| `finished_at` | timestamptz NULL |

### `memory.operator_turn_chunks`

Chunked embedding store for semantic recall. Each turn's text is split into ≤1500-character chunks, each
embedded independently. Recall takes `MIN(chunk_embedding <=> query_vec)` over all chunks of a turn.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `turn_id` | `BIGINT NOT NULL` | FK → `memory.operator_turns(id)` ON DELETE CASCADE |
| `chunk_idx` | `INTEGER NOT NULL` | 0-based ordinal within `(turn_id, chunk_role_id)` |
| `chunk_role_id` | `BIGINT NOT NULL` | FK → `memory.chunk_roles(id)` |
| `chunk_text` | `TEXT NOT NULL` | ≤1500 chars of source text |
| `chunk_embedding` | `vector(768) NOT NULL` | 768-dimension embedding (the configured `embedding.model`) |
| `embedding_model` | `TEXT NOT NULL` | Model identifier |
| `embedded_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_otc_turn`: `turn_id` (BTree)
- `idx_otc_embedding`: `chunk_embedding vector_cosine_ops` HNSW m=16 ef=64 — cosine ANN recall

---

### `memory.chunk_roles`

Lookup for `memory.operator_turn_chunks.chunk_role_id`: which side of the turn a chunk came from. Seeded
by the baseline. Deliberately unindexed as an FK target (`20260721030000_missing_fk_indexes.sql`): two
rows, never deleted.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `prompt`(1) `assistant`(2).

---


### `memory.lessons`

Operator/agent-authored memory entries scoped to a project. Pulled by `recall_project_context`. `kind_id`,
`stage_id`, `source_id`, `archived_reason_id` are FK lookups. `request_id` is a real FK ON DELETE SET NULL. Inserts and deletes publish `proxy.row_changed` (table `lessons`), and an update publishes only when `stage_id`, `embedded_at`, `project_id`, `source_id`, `revision` or `retired_at` changed, because usage-count updates change nothing the lesson worker filters on (`20261231235400_lesson_verdicts_and_people.sql`; `memory.lesson_shape_findings` publishes to the same table).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `source_turn_id` | `BIGINT NULL` | FK → `memory.operator_turns(id)` ON DELETE SET NULL |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL. The session that recorded the lesson; the injectable-lesson loader (`lessons/injectable.rs`) reads its `session_uuid` as `source_session`, and lesson supply never selects a lesson for the session that recorded it (#342) |
| `agent_id` | `BIGINT NULL` | FK → `agents.agents(id)` ON DELETE SET NULL |
| `agent_instance_id` | `BIGINT NULL` | FK → `agents.instances(id)` ON DELETE SET NULL |
| `duplicate_of_id` | `BIGINT NULL` | FK → `memory.lessons(id)` ON DELETE SET NULL (self-referential) |
| `request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL |
| `kind_id` | `BIGINT NOT NULL` | FK → `memory.lesson_kinds(id)` |
| `text` | `TEXT NOT NULL` | Full lesson text; no length cap, never truncated. A text that fails the rule-shape check is stored whole and flagged in `memory.lesson_shape_findings` |
| `stage_id` | `BIGINT NOT NULL DEFAULT 1` | FK → `memory.lesson_stages(id)` |
| `source_id` | `BIGINT NOT NULL DEFAULT 1` | FK → `memory.lesson_sources(id)` |
| `text_sha256` | `BYTEA NULL` | SHA-256 for dedup |
| `embedding` | `vector(768) NULL` | Embedding for semantic recall (the configured `embedding.model`) |
| `embedding_model` | `TEXT NULL` | |
| `embedded_at` | `TIMESTAMPTZ NULL` | |
| `consolidation_count` | `INTEGER NOT NULL DEFAULT 0` | |
| `last_consolidated_at` | `TIMESTAMPTZ NULL` | |
| `archived_at` | `TIMESTAMPTZ NULL` | |
| `archived_reason_id` | `BIGINT NULL` | FK → `memory.lesson_archived_reasons(id)` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `expires_at` | `TIMESTAMPTZ NULL` | NULL = never expires |
| `machine_uuid` | `UUID NULL` | FK → `projects.machines`. NULL = every machine; set = only the proxy on that machine supplies the lesson (`20261114210000`) |
| `topic` | `TEXT NULL` | Optional topic key for verb-grammar recall (`mem:recall`/`mem:update` tags). NULL for lessons written before the recall schema or via the MCP `record_lesson` tool |
| `placement_id` | `SMALLINT NULL` | FK → `memory.lesson_placements(id)`. Where the lesson belongs: decided in the write-time model call, or by the placement pass for lessons written without one. NULL = not placed yet. Only lessons placed as `skill` feed skill drafts |
| `placement_covered_by` | `TEXT NULL` | The memory file or skill, as the proposer was shown it, that already covers the lesson or that it belongs in |
| `placement_reason` | `TEXT NULL` | One sentence from the model saying why |
| `placed_at` | `TIMESTAMPTZ NULL` | When the placement was stored |
| `audience` | `TEXT NULL` | CHECK `lessons_audience_check`: `operator` (for the session a person works in) or `any` (for any session doing that work). NULL = not decided yet; the lesson proposer's audience pass sets it. Delivery gives `operator` and undecided lessons only to `interactive` and `unknown` sessions, and promotion keeps `operator` lessons out of the standing rules file (`20261230100004`, #604). `stage_role` = for the one role of a program's sessions that `audience_role` names, written by the lesson proposer for an interjection (`20261231212503`, #697) |
| `audience_role` | `TEXT NULL` | `<launcher>:<role, else stage>`, for example `temet_work:reviewer`. Set exactly when `audience = 'stage_role'` (CHECK `lessons_audience_role_check`) |
| `revision` | `INTEGER NOT NULL DEFAULT 1` | Goes up by one each time `text` changes (trigger `trg_lessons_revision`, `20261115140100_lesson_routes.sql`). The tag `[lesson:<id> rev:<revision>]` tells the proxy which wording a request holds |

**Constraints:**
- `lessons_placement_consistent`: `(placement_id IS NULL) = (placed_at IS NULL)`
- `lessons_archive_reason_consistent`: `(archived_reason_id IS NOT NULL) = (archived_at IS NOT NULL)`
- `lessons_consolidation_count_non_negative`: `consolidation_count >= 0`
- `lessons_duplicate_of_requires_archive`: `(duplicate_of_id IS NULL) OR (archived_reason_id = 1)`
- `lessons_embedding_consistent`: embedding, embedded_at, embedding_model must all be NULL or all non-NULL
- `lessons_stage_archive_consistent`: `(stage_id = 4) = (archived_at IS NOT NULL)`

**Indexes:**
- `idx_lessons_project`: `(project_id, created_at DESC)` (BTree)
- `idx_lessons_session_id`: `session_id` (BTree)
- `idx_lessons_session`: `(session_id, created_at DESC) WHERE NOT NULL` (BTree partial)
- `idx_lessons_agent_id`: `agent_id` (BTree)
- `idx_lessons_duplicate_of_id`: `duplicate_of_id` (BTree)
- `idx_lessons_agent_instance`: `(agent_instance_id, created_at DESC) WHERE NOT NULL` (BTree partial)
- `idx_lessons_daily_by_project`: `(project_id, created_at) WHERE stage_id=2` (BTree partial)
- `idx_lessons_raw_pending`: `(project_id, created_at) WHERE stage_id=1 AND embedded_at IS NULL` (BTree partial)
- `idx_lessons_injectable_global`: `(agent_id, stage_id, created_at DESC) WHERE stage IN (2,3) AND NOT archived AND project IS NULL` (BTree partial)
- `idx_lessons_injectable_project`: `(project_id, agent_id, stage_id, created_at DESC) WHERE stage IN (2,3) AND NOT archived AND project IS NOT NULL` (BTree partial)
- `idx_lessons_embedding`: `embedding vector_cosine_ops WHERE NOT NULL` HNSW m=16 ef=64 — semantic lesson recall
- `idx_lessons_topic`: `(project_id, topic) WHERE topic IS NOT NULL AND archived_at IS NULL` (BTree partial) — exact-match topic recall
- `idx_lessons_search_tsv`: GIN over the stored `search_tsv` (`GENERATED ALWAYS AS (to_tsvector('english', text)) STORED`), both added by `20261120100000_knowledge_search_stored_tsv.sql` in place of the expression index `idx_lessons_text_tsv` — the knowledge search's lesson branch matches and ranks lessons on the stored vector

---

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `portable_origin` | jsonb NOT NULL DEFAULT '{}' |

### `memory.lesson_routes`

Added in `20261115140100_lesson_routes.sql`. The one way each accepted lesson reaches sessions of its project,
decided by `mike learning promote` on a machine that holds a checkout (`crates/mike-lessons/src/lesson_promotion/`).
A lesson without a row is injected. Inserts, updates and deletes bump the `lessons` change generation, so the
proxy's lesson snapshot reloads.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT PRIMARY KEY` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE; indexed by `idx_lesson_routes_project` |
| `route` | `TEXT NOT NULL` | `standing` (written to the checkout's `.claude/rules/mike-lessons.md`), `injection` (the proxy delivers it) or `covered` (a hand-written `CLAUDE.md`, `AGENTS.md` or rules file already says it) |
| `covered_by` | `TEXT NULL` | Path of that file; set exactly when `route = 'covered'` |
| `revision` | `INTEGER NOT NULL` | The lesson revision the route was decided for |
| `decided_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `prompt_only_at` | `TIMESTAMPTZ NULL` | When a project review took the lesson out of the project's rules file (#997, `20261231229200`) or withdrew it because sessions that followed it were corrected; NULL when none did, and set back to NULL to give the lesson back. The next `mike learning promote` run then moves the route off `standing` |

### `memory.prompt_only_lessons` (view)

Added in `20261231229200_lessons_given_only_for_a_prompt.sql` (#997). The lessons that are given only for a
prompt: those a project review reworded, and those it took out of the rules file
(`lesson_routes.prompt_only_at`). A lesson's line is the lesson and every earlier text, following confirmed
`supersedes` relations with method `rewritten` and `decided_by = 'project_review'`. A rewrite by the shape
pass, which splits one lesson into several, is not followed. A text that a review has replaced is never a
`lesson_id`, only a `text_id` of the newest lesson of its line.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT` | The newest lesson of the line |
| `text_id` | `BIGINT` | One text of the line, the newest one included |

The record of such a lesson is the supplies of all its texts on every route but `standing`. Lesson selection
(`store/persistence/lessons/lesson_records.sql`), the situations (`refresh_situations.sql`) and the daily fit of
the probability of use (`judged_supplies.sql`) read it that way. Every other lesson has its own supplies on every
route as its record. The lesson page (`outcome_counts.sql`) and retirement (`retire_by_outcome.sql`) read each
text's own supplies.

### `memory.lesson_relations`

Added in `20260729020000_memory_lesson_relations.sql`. Directional "B updates A" graph between lessons
(`from_lesson_id` is the newer lesson, `to_lesson_id` the older one it supersedes, refines, recurs or
contradicts). Never a deletion mechanism: a row only records that a relationship was proposed and how it
was decided; archiving stays with `memory.consolidation_actions`. `candidate_distance` only nominated the
pair for comparison; direction and kind come from `evidence_json`, the rationales and adjudication. Written
by `crates/mike-lessons/src/lesson_relations/` (detection, rule-based and adjudicated pairs; the `lesson_relations`
`llm.calls` role) through `store/persistence/lesson_relations.rs`, and at lesson write time by
`store/persistence/lessons/write_time.rs` (`POST /api/lessons`, methods `write_time` and `rewritten`).
Operator decisions arrive through `POST /api/memory/relations/{id}/confirm` and `/reject`; the read is
`GET /api/memory/relations`; the nightly pass
(`lesson_worker/nightly.rs`, `apply_confirmed_lesson_relations`) acts on confirmed rows. Lesson files
import relations through `project_knowledge/lesson_relations_import.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate |
| `from_lesson_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` (NO ACTION). The newer, superseding/refining lesson |
| `to_lesson_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` (NO ACTION). The older lesson being updated |
| `kind_id` | `BIGINT NOT NULL` | FK → `memory.lesson_relation_kinds(id)` |
| `method_id` | `BIGINT NOT NULL` | FK → `memory.lesson_relation_methods(id)` |
| `status_id` | `BIGINT NOT NULL` | FK → `memory.lesson_relation_statuses(id)` |
| `candidate_distance` | `DOUBLE PRECISION NULL` | Cosine distance that nominated the pair; never decides kind, direction or status |
| `evidence_json` | `JSONB NOT NULL DEFAULT '{}'` | Verifiable claims only: quoted spans, artifact refs, timestamps |
| `proposer_model` | `TEXT NULL` | |
| `proposer_rationale` | `TEXT NULL` | The proposer's free-form reasoning |
| `adjudicator_model` | `TEXT NULL` | |
| `adjudicator_agrees` | `BOOLEAN NULL` | |
| `adjudicator_rationale` | `TEXT NULL` | |
| `detector_version` | `TEXT NOT NULL` | |
| `proposed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `decided_at` | `TIMESTAMPTZ NULL` | |
| `decided_by` | `TEXT NULL` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- `lesson_relations_not_self`: `from_lesson_id <> to_lesson_id`
- `lesson_relations_adjudicator_not_proposer`: `adjudicator_model IS NULL OR proposer_model IS NULL OR adjudicator_model <> proposer_model` — a model never adjudicates its own proposal
- `uq_lesson_relations_from_to_kind`: UNIQUE `(from_lesson_id, to_lesson_id, kind_id)`

**Indexes:**
- `idx_lesson_relations_from_lesson_id`: `from_lesson_id` (BTree)
- `idx_lesson_relations_to_lesson_id`: `to_lesson_id` (BTree)
- `kind_id`/`method_id`/`status_id` are deliberately unindexed: static lookup tables

**Triggers:** `lesson_relation_file_queue` (`20260920000009_lesson_file_sync.sql`) re-queues the
`from` lesson's portable file in `memory.lesson_file_changes` on every insert, update or delete;
`trg_lesson_relations_change_generation` / `_upd` (`20261102260000_change_generations.sql`) bump the
`lessons` row of `memory.change_generations`.

---

### `memory.lesson_relation_kinds`

Lookup for `memory.lesson_relations.kind_id`. Added in `20260729020000_memory_lesson_relations.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `supersedes`(1) `refines`(2) `recurs`(3) `contradicts`(4).

---

### `memory.lesson_relation_methods`

Lookup for `memory.lesson_relations.method_id`: how the relation was established. Rows 1–4 seeded in
`20260729020000_memory_lesson_relations.sql`; `write_time` and `rewritten` added by
`20261014190000_lesson_shape_findings.sql` for relations written with the lesson itself
(`store/persistence/lessons/write_time.rs`, `shape_apply.rs`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `declared`(1) `artifact_reference`(2) `adjudicated`(3) `operator`(4) `write_time`(5)
`rewritten`(6).

---

### `memory.lesson_relation_statuses`

Lookup for `memory.lesson_relations.status_id`. Added in `20260729020000_memory_lesson_relations.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `proposed`(1) `confirmed`(2) `rejected`(3) `contested`(4).

---

### `memory.consolidation_runs`

Added in `20260729010000_memory_consolidation_audit.sql`. One row per consolidation pass of the lesson
workers: `session` (`lesson_worker/session_consolidation.rs`) and `nightly` (`lesson_worker/nightly.rs`)
for one project each, `gc` (`lesson_worker/gc.rs`) and `upkeep` (`nightly.rs`) for the installation.
Runs exist only to group and time; all meaning lives on
`memory.consolidation_actions`, and there are deliberately no count columns here (totals are computed
on read). A `session` or `nightly` run is written in the transaction that changes its lessons
(`store/persistence/consolidation_audit.rs`), so one without an action is not stored. A `gc` run is
written the same way, and one that removed nothing is stored too, because its `started_at` says when
expired lessons were last checked. Each finished `gc` pass deletes the earlier `gc` runs that completed
without an action, so there is at most one such row, not one an hour. No pass of these three kinds
commits a `running` row, so one that is found was left by an earlier mike that stopped. The next `gc`
pass makes it `failed`, with the error `mike stopped before it finished`. An `upkeep` run
writes no actions. It is inserted as `running` before its work and finished in the transaction of its
effects (`store/persistence/upkeep_runs.rs`), so the run of a machine that died stays `running` and
is resumed, and the unique `cutoff` allows one per nightly hour. A run still unfinished at the next
nightly hour becomes `failed`. Read through `store/persistence/consolidation_reads/` for
`GET /api/memory/consolidation/runs` and `GET /api/memory/consolidation/runs/{id}`, by the Session Flow
projection (`session_flow/mike_memory.rs`) and the trace export (`api/session_flow/export_trace.rs`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate |
| `run_kind_id` | `BIGINT NOT NULL` | FK → `memory.consolidation_run_kinds(id)` |
| `trigger_id` | `BIGINT NOT NULL` | FK → `memory.consolidation_triggers(id)` |
| `status_id` | `BIGINT NOT NULL` | FK → `memory.consolidation_run_statuses(id)` |
| `started_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `finished_at` | `TIMESTAMPTZ NULL` | NULL exactly while `status_id = running`; set once the pass completes, partially completes, or fails |
| `error` | `TEXT NULL` | |
| `cutoff` | `TIMESTAMPTZ NULL` | The nightly hour an `upkeep` run belongs to; NULL for every other kind. Added in `20261231210700_project_work.sql` |

**Constraints:**
- `consolidation_runs_finished_consistent`: `(status_id = 1) = (finished_at IS NULL)`
- `consolidation_runs_cutoff_is_upkeep`: `(cutoff IS NOT NULL) = (run_kind_id = 4)`

**Indexes:**
- `idx_consolidation_runs_started_at`: `started_at DESC` (BTree)
- `consolidation_runs_cutoff`: unique `cutoff` (BTree)
- `run_kind_id`/`trigger_id`/`status_id` are deliberately unindexed: static lookup tables

**Triggers:** `trg_consolidation_runs_row_changed` (insert/delete) and
`trg_consolidation_runs_row_changed_update` (update, only when a value changed) call
`mike.notify_row_changed_consolidation_runs()`, which `pg_notify`s `proxy.row_changed` with
`{table: 'consolidation_runs', id, op}` and no `session_id` (the table is global).

---

### `memory.consolidation_run_kinds`

Lookup for `memory.consolidation_runs.run_kind_id`. Added in `20260729010000_memory_consolidation_audit.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `session`(1) `nightly`(2) `gc`(3) `upkeep`(4) `project_repair`(5).

`project_repair` was added in `20261231211500_reattribute_sentinel_lessons.sql` (mike#570): one run that
moved the lessons left on the `(no project)` sentinel to the project their session is in.

---

### `memory.consolidation_triggers`

Lookup for `memory.consolidation_runs.trigger_id`: what started the pass. Added in
`20260729010000_memory_consolidation_audit.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `schedule`(1) `startup_catchup`(2) `manual`(3).

---

### `memory.consolidation_run_statuses`

Lookup for `memory.consolidation_runs.status_id`. Added in `20260729010000_memory_consolidation_audit.sql`.
`running` is a durable in-flight marker, not just a terminal label (see `memory.consolidation_runs`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `running`(1) `completed`(2) `partial`(3) `failed`(4).

---

### `memory.consolidation_actions`

Added in `20260729010000_memory_consolidation_audit.sql`. One row per lesson per consolidation decision:
the decision record of what a pass evaluated, how it decided and against what. Identity and text columns
are denormalised on purpose, because GC hard-deletes the lesson row: the `_uuid`/`_text`/`files_touched`
copies are what survive the delete, and `lesson_text` carries the full text on every row, never sliced.
Written by `record_consolidation_actions` (`store/persistence/consolidation_audit/record_actions.sql`) from
`store/persistence/lessons/consolidation.rs` and `retention.rs`; `project_merge.rs` re-points
`project_id` when projects merge. Read through `store/persistence/consolidation_reads/` for
`GET /api/memory/decisions` (the run-agnostic newest-first decision feed), `GET /api/lessons/{id}/history`,
`GET /api/sessions/{id}/memory-actions` and the run detail route, and by the Session Flow projection
(`session_flow/mike_memory.rs`, `session_flow/cursor.rs`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `run_id` | `BIGINT NOT NULL` | FK → `memory.consolidation_runs(id)` ON DELETE CASCADE |
| `lesson_id` | `BIGINT NULL` | FK → `memory.lessons(id)` ON DELETE SET NULL |
| `lesson_uuid` | `UUID NOT NULL` | Survives the lesson's hard delete |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` ON DELETE SET NULL |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL |
| `session_uuid` | `UUID NULL` | Denormalised session UUID; what the row-change notification carries |
| `source_turn_id` | `BIGINT NULL` | FK → `memory.operator_turns(id)` ON DELETE SET NULL |
| `files_touched` | `TEXT[] NULL` | |
| `agent_id` | `BIGINT NULL` | FK → `agents.agents(id)` ON DELETE SET NULL |
| `lesson_text` | `TEXT NOT NULL` | The full lesson text being judged, on every action row |
| `action_kind_id` | `BIGINT NOT NULL` | FK → `memory.consolidation_action_kinds(id)` |
| `outcome_id` | `BIGINT NOT NULL` | FK → `memory.consolidation_outcomes(id)` |
| `error` | `TEXT NULL` | The specific skip/failure cause (empty embedding, embed error, neighbour search error, …) |
| `before_stage_id` | `BIGINT NULL` | FK → `memory.lesson_stages(id)` |
| `after_stage_id` | `BIGINT NULL` | FK → `memory.lesson_stages(id)` |
| `decided_by_id` | `BIGINT NULL` | FK → `memory.consolidation_decided_by(id)` |
| `distance` | `REAL NULL` | Measured cosine distance at decision time |
| `threshold` | `REAL NULL` | The threshold in effect at decision time, so a later config change cannot rewrite history |
| `embedding_model` | `TEXT NULL` | |
| `counterpart_lesson_id` | `BIGINT NULL` | FK → `memory.lessons(id)` ON DELETE SET NULL. The neighbour this lesson was judged against |
| `counterpart_uuid` | `UUID NULL` | |
| `counterpart_text` | `TEXT NULL` | The neighbour's text, so both sides of the decision are visible |
| `runners_up` | `JSONB NOT NULL DEFAULT '[]'` | Ranks 2–3 of the compared neighbour set: `[{lesson_id, distance}, …]` |
| `rank_detail` | `JSONB NULL` | Trim-only evidence: the `consolidation_count`/`created_at` rank and the excess `n` that made the row a target |
| `injection_count` | `INTEGER NULL` | How many times the lesson had been injected as of this decision; the only place that evidence survives a GC delete |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- `consolidation_actions_outcome_error_consistent`: `(outcome_id = 1) = (error IS NULL)`

**Indexes:**
- `idx_consolidation_actions_run_id`: `run_id` (BTree)
- `idx_consolidation_actions_lesson_id`: `lesson_id` (BTree)
- `idx_consolidation_actions_session_id`: `session_id` (BTree)
- `idx_consolidation_actions_source_turn_id`: `source_turn_id` (BTree)
- `idx_consolidation_actions_project_created`: `(project_id, created_at DESC)` (BTree)
- `idx_consolidation_actions_counterpart_lesson_id`: `counterpart_lesson_id` (BTree)
- `idx_consolidation_actions_agent_id`: `agent_id` (BTree)
- `idx_consolidation_actions_files_touched`: `files_touched` (GIN)
- `idx_consolidation_actions_created_at`: `created_at DESC` (BTree) — the run-agnostic decision feed
- `action_kind_id`/`outcome_id`/`before_stage_id`/`after_stage_id`/`decided_by_id` are deliberately unindexed: static lookup tables

**Triggers:** `trg_consolidation_actions_row_changed` (insert/delete) and
`trg_consolidation_actions_row_changed_update` (update, only when a value changed) call
`mike.notify_row_changed_consolidation_actions()`, which `pg_notify`s `proxy.row_changed` with
`{table: 'consolidation_actions', id, session_id: session_uuid, op}`.

---

### `memory.consolidation_action_kinds`

Lookup for `memory.consolidation_actions.action_kind_id`. Added in
`20260729010000_memory_consolidation_audit.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `promoted_to_daily`(1) `promoted_to_long_term`(2) `archived_duplicate`(3)
`archived_trimmed`(4) `archived_expired`(5) `deleted_expired`(6) `evaluated`(7) `reattributed_project`(8).

`reattributed_project` was added in `20261231211500_reattribute_sentinel_lessons.sql`: the lesson moved
from the `(no project)` sentinel to the project in `project_id`, which is the project of its session. Its
stage did not change, so `before_stage_id` equals `after_stage_id`.

---

### `memory.consolidation_outcomes`

Lookup for `memory.consolidation_actions.outcome_id`. Added in
`20260729010000_memory_consolidation_audit.sql`. `applied` is the only outcome with a NULL `error`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `applied`(1) `failed`(2) `skipped`(3).

---

### `memory.consolidation_decided_by`

Lookup for `memory.consolidation_actions.decided_by_id`: the rule that decided the action. Added in
`20260729010000_memory_consolidation_audit.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `embedding_distance`(1) `rank_order`(2) `expiry`(3).

---

### `memory.lesson_injections`

Added in `20260729010000_memory_consolidation_audit.sql`. Live attribution: which request got which lesson
injected. CASCADE (not SET NULL) on `lesson_id`/`request_id` because this table tracks rows that still
exist; it is not an audit trail meant to survive its subjects' deletion
(`memory.consolidation_actions.injection_count` carries that evidence past a GC delete). The proxy's lesson
stage writes a row per injected lesson (`record_lesson_injections`,
`store/persistence/lesson_injections/record.rs`, `origin = 'proxy'`); when the mike mod delivered the
lessons as hook context instead, the proxy finds `[lesson:<id>]`-tagged text already in the client's
request and writes one row per session and lesson on the first request that carried it
(`record_mod_lesson_injections`, `mod_origin.rs`, `origin = 'mod'`); `backfill.rs` is the historical
lesson→request backfill. Read by `GET /api/memory/lesson-outcomes` (`outcomes.rs`),
`GET /api/sessions/{id}/lessons` (`session.rs`), the
improvement exposures queries (`improvement/lesson_exposures*.sql`), `consolidation_reads/lesson_injections.sql`,
`session_delivery/evidence.rs` and the Session Flow projection (`session_flow/mike_requests.rs`, `cursor.rs`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `lesson_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL |
| `injected_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `lane_id` | `BIGINT NOT NULL` | FK → `memory.lesson_injection_lanes(id)` |
| `persona` | `TEXT NULL` | |
| `origin` | `TEXT NOT NULL DEFAULT 'proxy'` | Added by `20261014220000_lesson_injection_origin.sql`. `proxy`: the proxy's lesson stage added the text to the outgoing request. `mod`: the mike mod added it as hook context and the client sent it |

**Constraints:**
- `lesson_injections_origin_check`: `origin IN ('proxy', 'mod')`

**Indexes:**
- `idx_lesson_injections_lesson_id`: `lesson_id` (BTree)
- `idx_lesson_injections_request_id`: `request_id` (BTree)
- `idx_lesson_injections_session_injected`: `(session_id, injected_at DESC)` (BTree)
- `idx_lesson_injections_lesson_request`: UNIQUE `(lesson_id, request_id)` (`20260729020000_memory_lesson_relations.sql`) — the `ON CONFLICT` arbiter for the backfill and the mod recorder
- `lane_id` is deliberately unindexed: two-row static lookup table

**Triggers:** `trg_lesson_injections_row_changed` (insert/delete) and
`trg_lesson_injections_row_changed_update` (update, only when a value changed) call
`mike.notify_row_changed_lesson_injections()`, which `pg_notify`s `proxy.row_changed` with
`{table: 'lesson_injections', id, session_id, op}`; `session_id` is resolved from `session_id` when set,
else through `request_id`.

---

### `memory.lesson_injection_lanes`

Lookup for `memory.lesson_injections.lane_id`: which request lane the lesson was injected into. Added in
`20260729010000_memory_consolidation_audit.sql`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `primary`(1) `subagent`(2).

---

### `memory.lesson_delivery_arms`

Added in `20261014180000_mod_lesson_delivery.sql`, with the `mod_lesson_delivery` feature toggle (global,
default on since #1082). While the toggle is on, a client that asks for them (tether) adds lessons as hook context at
prompt submit and the proxy stops injecting lessons into the sessions it serves. One row per session whose
client asked. Written by `record_lesson_delivery` (`store/persistence/lesson_injections/delivery_arm.rs`)
from `POST /api/lessons/for-prompt`; read at startup by `recent_client_sessions` (`holdings.rs`) to rebuild
the set of client sessions. New rows are always `mod`; `control` rows are from the comparison that ended on
2026-11-17 and are kept.

| Column | Type | Purpose |
|---|---|---|
| `session_uuid` | `UUID PRIMARY KEY` | |
| `arm` | `TEXT NOT NULL` | CHECK `IN ('mod', 'control')` |
| `decided_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `last_call_at` | `TIMESTAMPTZ NULL` | The client's last call; added in `20261117160000_lesson_holdings.sql` |
| `declared_at` | `TIMESTAMPTZ NULL` | No longer written since #631: tether's `lessons` declaration is the `lessons` stage in `sessions.client_stages`. Added in `20261117170000_lesson_client_declared.sql` |
| `last_delivery_at` | `TIMESTAMPTZ NULL` | Set only by a delivery that carried at least one lesson |
| `deliveries` | `INTEGER NOT NULL DEFAULT 0` | How many captured requests of the session carried at least one lesson that its client had put in. An answer of `/api/lessons/for-prompt` alone counts nothing since #718 |
| `lessons_delivered` | `INTEGER NOT NULL DEFAULT 0` | Running total of the lessons those requests carried, one for each row they added to `memory.supplied_items` |
| `bytes_delivered` | `BIGINT NOT NULL DEFAULT 0` | Running total of bytes delivered |

**Indexes:**
- `idx_lesson_delivery_arms_decided_at`: `decided_at DESC` (BTree)

---

### `memory.lesson_supply_calls`

Added in `20261226100000_lesson_supply_calls.sql` (#342). One row per lesson selection: route `mod` for
every answer of `POST /api/lessons/for-prompt`, route `proxy` for each run of the `session_lessons` stage that
ranked lessons (not when it stood aside for a client, or for a subagent, tool-loop or project-less request),
route `step` for each time a client asked after a tool step.
Written in the background after the answer by `record_lesson_supply_call`
(`store/persistence/lesson_injections/supply_calls.rs`); the session is resolved from its uuid in the insert,
so a call for a session with no `sessions.sessions` row is not recorded. Each count is the number of
candidates one filter dropped, applied in the column order below by the shared candidate filter
(`lesson_delivery/candidates.rs`), the relevance ranking and the `lesson_supply` decision.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `route` | `TEXT NOT NULL` | CHECK `IN ('mod', 'proxy')` |
| `called_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `pool` | `INTEGER NOT NULL DEFAULT 0` | Distinct lessons of the session's project and the shared set |
| `not_injection` | `INTEGER NOT NULL DEFAULT 0` | Routed `standing` or `covered` |
| `agent` | `INTEGER NOT NULL DEFAULT 0` | A subagent persona's lessons |
| `own` | `INTEGER NOT NULL DEFAULT 0` | Recorded by this session (`memory.lessons.session_id`) |
| `held` | `INTEGER NOT NULL DEFAULT 0` | Held by the client (`held`, `held_versions`), tagged in the body, or in the session's holdings |
| `topic_withheld` | `INTEGER NOT NULL DEFAULT 0` | Withheld because something else carries it: an installed and opened skill for its topic, a document it repeats (placement `nowhere`), or an accepted rule or agent text. With the recall injector on, the mod route leaves out every such lesson and the proxy route names it by topic. A shared lesson is left out, on both routes, only on a machine where one of the user's own rules already says it |
| `jev_held_earlier` | `INTEGER NOT NULL DEFAULT 0` | Held by that decision earlier in this context |
| `below_floor` | `INTEGER NOT NULL DEFAULT 0` | Ranked under the relevance floor |
| `situation_held` | `INTEGER NOT NULL DEFAULT 0` | Above the floor but held back by the situation rule (#705, `20261231212404`): a situation score below -0.10 on six or more judged supplies, or no use in 20 or more |
| `unlikely` | `INTEGER NOT NULL DEFAULT 0` | Placed by the situation rule but with a probability of use under the calibration's floor (#736, `20261231223700`) |
| `over_budget` | `INTEGER NOT NULL DEFAULT 0` | Above the floor but past the 6,000-byte budget or the lesson limit. Includes a worked example if the prompt has fewer than two questions left. |
| `jev_held` | `INTEGER NOT NULL DEFAULT 0` | Held by the `lesson_supply` decision on this call |
| `not_yet` | `INTEGER NOT NULL DEFAULT 0` | Lessons whose situation has not come up in this prompt, by the `lesson_supply` decision (#997, `20261231229200`). They are asked about again at the next prompt |
| `no_answer` | `INTEGER NOT NULL DEFAULT 0` | Lessons that open with a situation and were left out because no usable answer about it was there: no decision model, shadow mode, a failed call or an answer still on its way (#997, `20261231229200`) |
| `best_score` | `REAL NULL` | The best relevance score; NULL when nothing was ranked |
| `best_probability` | `REAL NULL` | The best probability of use among the lessons the floor judged: those over the text cut that the situation rule let through, without the ones that go out only as a topic line; NULL when there was none (#736) |
| `floor` | `REAL NULL` | The relevance floor, `max(0.05, 0.5 × best)`; NULL for an empty query |
| `semantic_ready` | `BOOLEAN NULL` | Whether the query had a vector; NULL when ranking did not run |
| `supplied` | `INTEGER NOT NULL` | Lessons supplied |
| `reason` | `TEXT NOT NULL` | `supplied`, or the first filter that left no candidates: `no_candidates` (empty pool, or only non-injection and agent lessons), `own`, `held`, `topic_withheld`, `jev_held_earlier`, `below_floor`, `situation_held`, `unlikely`, `over_budget`, `jev_held`, `not_yet`, `no_answer`; `off` and `state_unknown` for the mod route's early exits (toggle off; session state did not load in time). CHECKed |

**Indexes:**
- `idx_lesson_supply_calls_called_at`: `called_at` (BTree)
- `idx_lesson_supply_calls_session`: `(session_id, called_at)` (BTree)

---

### `memory.lesson_holdings`

Added in `20261117160000_lesson_holdings.sql`. Which lesson, at which revision, each session was given, so
the `session_lessons` stage never injects a lesson the session holds, across restarts. Written by
`record_lesson_holdings` (`store/persistence/lesson_injections/holdings.rs`) from `POST
/api/lessons/for-prompt` (route `mod`) and from the stage (`proxy` when it injects, `body` for a lesson tag
it sees in a request); a client `refresh` changes no holding (a compaction makes the lessons offerable again through the context record). Read at
startup by `recent_lesson_holdings` (the last seven days) into the in-memory record the stage and the
client route's selection check. A lesson the proxy injected counts as held only while the session's current
thread root holds the block that carried it (`block_source`, `block_sha256`, added in
`20261205060100_lesson_holdings_carrier_block.sql`, temet-ai/mike#617); after a compaction it may go again.
Rows with no block (routes `mod` and `body`) count as held until the revision changes or the client refreshes.

| Column | Type | Purpose |
|---|---|---|
| `session_uuid` | `UUID NOT NULL` | Part of the primary key |
| `lesson_id` | `BIGINT NOT NULL` | FK `memory.lessons(id)` ON DELETE CASCADE; part of the primary key |
| `revision` | `INTEGER NOT NULL` | The lesson's revision the session holds |
| `route` | `TEXT NOT NULL` | CHECK `IN ('mod', 'proxy', 'body')` |
| `held_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Set again when the held revision or block changes |
| `block_source` | `TEXT NULL` | Source attribute of the block that carried a proxy-injected lesson |
| `block_sha256` | `TEXT NULL` | SHA-256 of that block's trimmed inner text, as `requests.injected_blocks.content_sha256` |

**Indexes:**
- primary key `(session_uuid, lesson_id)`
- `idx_lesson_holdings_held_at`: `held_at DESC` (BTree)

---

### `memory.change_generations`

Added in `20261102260000_change_generations.sql`. A change counter per derived dataset, bumped by
row-level triggers on the tables the dataset reads. Workers that cache a dataset in memory read one row by
primary key to learn whether to reload, instead of hashing the source tables on every tick. The UPDATE
triggers fire only when a watched value really changed, so no-op writes (re-projection, upserts that change
nothing, `last_seen` bumps) leave the counters alone. `memory.bump_change_generation()` is the trigger
function; its arguments name the rows to bump. It locks them in name order first, so two statements that
bump the same rows cannot deadlock (`20261231229100_change_counters_locked_in_name_order.sql`). Read by
`store/persistence/lessons/injectable.rs` (the
`lessons` row, together with a count of lessons past `expires_at`, since a lesson can leave the injectable
set by time without a write), `lessons/vectors.rs` (`lessons`) and the change-record watch
(`change_record/watch/working.rs`, `session_projects`). The proxy's lesson snapshot keys its lessons by
project id and holds no map of sessions to project paths: a request's project comes from the request
signals, so the snapshot follows only the `lessons`, `skill_installs` and `agents` rows.

| Column | Type | Purpose |
|---|---|---|
| `name` | `TEXT PRIMARY KEY` | The derived dataset |
| `generation` | `BIGINT NOT NULL DEFAULT 0` | Incremented on every relevant change |
| `changed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

Seeded rows: `lessons`, `session_projects`; `thread_cards` and `thread_card_sources` are added by
`20261109170000_thread_cards.sql`. `thread_card_sources` is read every 10 s by the memory-keeper card
worker (`store/persistence/work_threads/cards/scan.rs`); `thread_cards` tells each machine's card
snapshot to reload. `skill_installs` and `agents` are added by
`20261123090000_skill_installs_and_agents_generations.sql`: the lesson worker keeps the topic-withheld
lesson ids (`lessons`, `skill_installs`, `agents`) and the agent alias map (`agents`) until one of those
rows moves (`PersistHandle::kept_while_named_generations_hold`, `generation_memo.rs`). `project_locations`,
`recall_topics` and `filter_rules` are added by `20261209110003_project_state_generations.sql`; each
process follows them through `project_state::refresh::follow_generation`, which wakes on the
`change_generations` notice: `project_locations` reloads the `LocationIndex` and resumes owed
re-placements, `recall_topics` reloads the live rows of `memory.recall_topics`, and `filter_rules`
rebuilds the filter rule set.
`settings_in_force` is added by `20261211100006_settings_in_force_generation.sql` (#629): the generation
of the shared settings tables. A running mike records the generation it has loaded in
`state.boots.settings_version` and is behind while that is below this row (`state.mike_now.settings_behind`).

**Triggers that bump it:**
- `lessons`: `trg_lessons_change_generation`/`_upd` on `memory.lessons`, `trg_lesson_relations_change_generation`/`_upd` on `memory.lesson_relations`, `trg_lesson_shape_findings_change_generation`/`_upd` on `memory.lesson_shape_findings`
- `lessons` and `session_projects`: `trg_projects_path_change_generation`/`_upd` on `projects.projects` (insert, delete, change of `project_path`)
- `session_projects`: `trg_sessions_project_change_generation`/`_del`/`_upd` on `sessions.sessions` (rows with a `location_uuid` or `project_resolution = 'operator'`; updates of `project_id`, `location_uuid`, `project_resolution`)
- `skill_installs`: `trg_skill_installs_change_generation`/`_upd` on `memory.skill_installs` (insert, delete, a change of `project_id`, `folder`, `lesson_watermark` or `retired_at`)
- `agents`: `trg_agents_change_generation`/`_upd` on `agents.agents` (insert, delete, a change of `name`, `persona_aliases` or `name_variants`)
- `thread_cards`: `trg_thread_cards_change_generation`/`_upd` on `work.thread_cards` (insert, delete, and an update that changes `card`, `text`, `content_hash`, `refs` or `stale_text`; advancing `source_max_at` or `built_at` alone does not bump it)
- `project_locations`: `trg_locations_generation_ins`/`_del`/`_upd` on `projects.locations` (insert, delete, a change of `root_path`, `project_id` or `machine_uuid`, or `gone_at` turning NULL or non-NULL) and `trg_projects_locations_generation_upd` on `projects.projects` (a change of `merged_into_id`)
- `recall_topics`: `trg_recall_topics_generation_ins`/`_upd`/`_del` on `memory.recall_topics` (once per statement that changed rows)
- `filter_rules`: `trg_rules_generation_ins`/`_del` (once per statement that changed rows) and `trg_rules_generation_upd` (per row that changed) on `rules.rules`
- `settings_in_force`: `trg_settings_in_force_generation`/`_upd` on `config.settings` (insert, delete, a change of `key` or `value`), `trg_machine_settings_in_force_generation`/`_upd` on `config.machine_settings` (insert, delete, a change of `machine_uuid`, `key` or `value`), `trg_feature_toggles_in_force_generation`/`_upd` on `config.feature_toggles` (insert, delete, a change of `key`, `enabled` or `operator_set`); migrations `20261211100007` to `20261211100009`. An equal-value upsert moves `updated_at` and bumps nothing
- `thread_card_sources`: `trg_thread_card_candidates_card_sources` on `work.thread_card_candidates` (insert or delete, once per statement), `trg_threads_card_sources`/`_upd` on `work.threads` (any change), `trg_thread_state_card_sources`/`_upd` on `work.thread_state` (the state fields, `files` and `updated_at`), `trg_thread_log_card_sources`/`_upd` on `work.thread_log` (any change), `trg_thread_sessions_card_sources`/`_upd` on `work.thread_sessions` (insert, delete, a change of `contribution`; not `last_seen_at`)

The same migration adds `idx_lessons_expires_at` on `memory.lessons (expires_at) WHERE expires_at IS NOT NULL`
for the expiry count.

---

### `memory.lesson_changes`

Added in `20270101003000_lesson_changes.sql`. One row per change of a lesson's text, topic, audience, home or
archive reason, with the value it had before. The trigger `trg_lessons_record_change` on `memory.lessons` writes
it, so changes by an older build, a file import or plain SQL are there too. Undoing a topic merge, resolving a
topic's former name and rebuilding what a lesson looked like at an earlier time read it
(`crates/mike-lessons/src/store/persistence/lessons/topic_merges.rs`, `topics.rs`, `lesson_evidence/sql/`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT PRIMARY KEY` | Identity |
| `lesson_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `field` | `TEXT NOT NULL` | CHECK `IN ('text', 'topic', 'audience', 'placement', 'archived')` |
| `old_value`, `new_value` | `TEXT NULL` | The value before and after; never equal |
| `lesson_revision` | `INTEGER NOT NULL` | The lesson's revision after the change |
| `cause` | `TEXT NULL` | What changed it, as the writer said in the transaction setting `mike.lesson_change`. NULL: it did not say |
| `attempt_id` | `UUID NULL` | The decision behind it, `decisions.attempts.id` |
| `batch` | `UUID NULL` | Changes made together, such as one topic merge |
| `changed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:** `lesson_changes_lesson`, `lesson_changes_batch`, `lesson_changes_attempt`, and `lesson_changes_topic`
on `(old_value, id DESC)` for topics.

---

### `memory.topic_merges`

Added in `20270101003000_lesson_changes.sql`. Two topics of a project and what became of the question whether they
are one: `suggested`, `merged`, `undone` or `kept_apart`. The proposer writes the first two
(`apply_topic_merges`), the web app the others through `POST /api/lessons/topic-merges/{id}/decision`. A pair that
is `undone` or `kept_apart` is never compared again. `found_by` says how the pair was found (`same_name`,
`shared_words`, `meaning`), `probability` how sure the answer was, and `batch` which rows of
`memory.lesson_changes` an undo takes back. `lessons` is how many the last change of `status` moved: into the other
topic for `merged`, back for `undone` (fewer than before when some were filed elsewhere since), and 0 for
`suggested` and `kept_apart`. Unique on `(project_id, from_topic, to_topic)`. A merge moves only lessons that are
placed in a skill and not archived. `GET /api/lessons/topic-merges` counts those for both topics as they are now, and
`GET /api/lessons/topic-merges/{id}/lessons` lists them, with `moved` on those that the merge brought over.

---

### `memory.proposal_impressions`

Added in `20270101003000_lesson_changes.sql`. What a review list showed: one row per open proposal and place, at
most one an hour for the same place. `subject` is `lesson:<id>`, `skill_draft:<id>` or `directive:<id>`,
`ordering` is `suggested`, `shuffled` or `oldest_first`, `chance` is how likely the proposal was to get that place,
and `accept` is the guess shown beside it, NULL when none was. A decision made beside a guess is kept as assisted
and teaches nothing. Written and read by `crates/mike-base/src/llm/decisions/proposal_list.rs`.

---

### `memory.recall_topics`

Added in `20261209110010_recall_topics.sql`. The recall injector's answers for topics that matched no
lesson, kept across restarts and shared between machines (`crates/mike-lessons/src/recall_injector/recall_topics/`).
Each process holds the live rows in memory and answers from there on the request path; new answers are
queued and written in the background. Readers keep a mapped answer 24 hours and an unmapped one 1 hour,
and load at most 2,000 rows, newest first. A project merge moves the source project's rows to the target.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `topic` | `TEXT NOT NULL` | The topic a session asked for |
| `mapped` | `TEXT NULL` | The known topic it maps to; NULL is a negative answer (asked, nothing known) |
| `seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the answer was last written |
| `policy` | `TEXT NULL` | The question set that gave the answer (`20270101003000_lesson_changes.sql`). Readers load only rows of the current one |

**Primary key:** `(project_id, topic)`. **Index:** `recall_topics_seen` on `seen_at DESC`.
**Triggers:** `trg_recall_topics_generation_ins` / `_upd` / `_del` bump the `recall_topics` row of
`memory.change_generations` once per statement that changed rows.

---

### `memory.keeper_supplies`

Added in `20261109170001_keeper_supplies.sql`. What memory-keeper supplied to each session: one row per
supply, recorded after the block was returned so the route's latency does not include it
(`memory_keeper/record.rs`). Since `20261111170500_supplied_items.sql` every supply is recorded, not
only the first per session and card, and the row also keeps `block_hash` (the `[keeper:<hash>]`
marker), `card_text` (the block supplied, whole), `score` (the resolver score of the best thread) and
`chance` (the keeper arm share, the same for both arms). There is no UNIQUE or index on
`content_hash` or `block_hash`. The source of the supply rate and of resolution accuracy, and of the
route, score and chance `memory.supplied_items` copies for a card.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `session_uuid` | `UUID NOT NULL` | Soft reference to `sessions.sessions.session_uuid` |
| `thread_id` | `BIGINT NULL` | FK → `work.threads(id)` ON DELETE CASCADE; NULL for a control-arm session or a prompt that resolved to no thread |
| `content_hash` | `TEXT NULL` | `work.thread_cards.content_hash` of the card supplied; not indexed |
| `carrier` | `TEXT NOT NULL` | CHECK `tether`, `mod`, `proxy` |
| `arm` | `TEXT NOT NULL` | CHECK `keeper`, `control`; `control` rows are from the holdout that ended on 2026-12-04, and every new row is `keeper` |
| `resolution` | `TEXT NOT NULL` | CHECK `one`, `several`, `none`, `earlier`, `session_current` (`20261227100000`: the picked threads had no entry by another session newer than what the session last received or wrote, so nothing was supplied) |
| `signals` | `JSONB NOT NULL DEFAULT '{}'` | The resolver signals behind the resolution |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_keeper_supplies_session_thread`: `(session_uuid, thread_id)` (BTree)

The view `memory.sent_cards` (`20270101012400`, #718) has the first delivery of each card text in a session with the one decision that is known to have sent it: `keeper_supply_id`, `session_uuid`, `thread_id`, `block_hash`, `signals`, `sent_at`, `supplied_item_id` and `supplied_at`. A text that two decisions had sent before it arrived has no row.

---

### `memory.supplied_items`

Added in `20261111170500_supplied_items.sql` (issue #164). One row per lesson or work-thread card
supplied with a request, and since #626 (`20261213100008`, validated by `20261213100009`) each recall topic, written
from a task spawned right after the request id is minted (`lesson_delivery/supplied.rs`, called from
`proxy/engine/capture_register.rs`; SQL `store/persistence/supplied_items/record_lessons.sql`,
`record_topics.sql`, `record_cards.sql`). Lessons the proxy stage added come from the stage's injected
ids; lessons the mike mod added are the `[lesson:<id>]` lines under its heading, tether's the `Lesson
recorded from earlier sessions in this project [lesson:<id>]` lines; cards are the `[keeper:<hash>]`
markers in the client's body (mod or tether) and the cards the proxy stage added on this request, joined to the newest
`memory.keeper_supplies` row of the session with that `block_hash`. Proxy topics come from the stage's
injected list; mod and tether topics are read from the body by `recall_injector::client_topics::topics_of`.
Client lessons and topics are read only where a client puts them (`client_text.rs`: a line of its own in a
system message, or in a reminder in a user message), never from a tool result, and only in the messages
the request adds (`lesson_delivery/new_messages.rs`): those after its last answer, or all of them on a
continued thread. What stands before the last answer is history, which a session started as a copy of
another one has from its first request (#1048). A client lesson that mike did not choose for the session
records nothing either. A client lesson or topic gets no second row from another request of the same
operator turn, and else none when one exists since the context the request was sent in began (the newest
`state.session_contexts` row whose `began_at` is not after the request's `created_at`, #1001; a compaction
request is stored after the next context has begun). For a lesson supplied again after its hold (#737) it
is skipped when there are as many rows as there were supplies. In another turn, a request that starts a
context or continues a thread records every client item it adds. A client card has at most one row per
supply in `memory.keeper_supplies`. `20261231230500` removed the rows that #1048 describes.
A proxy-added item is recorded on the request it was added to, and no write adds a second row for its
own request. Read by `GET /api/supplied-items` (MCP `list_supplied_items`) and
`/figures`, by the supply-verdict pass, which judges a card once per (operator turn, session,
`card_hash`), skipping the other copies of a pair that already has a verdict (`pending_verdicts.sql`), and at boot to
restore the topics each session holds in its current context.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE; the request that carried the item |
| `item_kind` | `TEXT NOT NULL` | CHECK `supplied_items_kind_check` `IN ('lesson', 'card', 'topic')` |
| `topic` | `TEXT NULL` | The recall topic; set exactly for a topic row (CHECK `supplied_items_topic_shape`) |
| `lesson_id` | `BIGINT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE; set exactly for a lesson |
| `thread_id` | `BIGINT NULL` | FK → `work.threads(id)` ON DELETE SET NULL; a card's thread when it named one |
| `card_hash` | `TEXT NULL` | The card's marker hash; set exactly for a card; not indexed |
| `route` | `TEXT NOT NULL` | CHECK `IN ('proxy', 'mod', 'tether', 'standing')`; `standing` rows are added by the supply-verdict pass for the standing-file lessons closest to a turn (`record_standing.sql`), once per session and lesson, and only for lessons in the session's `memory.standing_lessons_seen` row, so the session's own requests carried the lesson's line in the rules file block. Unjudged standing rows recorded before that rule were deleted by `20261229100101` |
| `score` | `DOUBLE PRECISION NULL` | Lesson: the ranker relevance that chose it, remembered in process (`lesson_delivery::remember_scores`). Card: the resolver score. NULL when not known |
| `chance` | `DOUBLE PRECISION NULL` | Probability that a request like this is given the item: 1 for a lesson the decision model kept, the let-through share for a lesson it held that went out anyway (`decision_labels.let_through_percent`, or `let_through_percent_programs` in a session that a program runs), written with the row from the session memo `lesson_assignment`; 1 for a card (cards recorded before 2026-12-04 carry the 0.8 keeper share of the ended holdout). A lesson's chance under 1 without a `decision_attempt` was put there before #718 by session, lesson and time, and counts for neither arm. CHECK 0 to 1. NULL on a lesson that a decision did send, when it cannot be told which decision, for which words or for which place |
| `item_text` | `TEXT NOT NULL` | The text supplied, whole |
| `supplied_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `chosen_by` | `TEXT NULL` | CHECK `IN ('situation', 'text', 'step')`; `step` is a lesson given after a tool step (`20270101009100`). The rule that chose a lesson mike supplied (#705, `20261231212401`), from the session memo `lesson_choice`; a lesson with no memo is `text`, the rule for every lesson without a situation score. NULL on cards, topics, `standing` rows, rows older than the column, and when the session's memos did not load |
| `situation_score` | `DOUBLE PRECISION NULL` | The situation score that ranked it; NULL unless `chosen_by` is `situation` |
| `use_probability` | `DOUBLE PRECISION NULL` | The chance that the session uses the lesson, as the fit in force saw it (`memory.lesson_selection_fits`, #717), from the session memo `lesson_choice`; before `20261231237000`, as a calibration fitted on verdicts of models saw it. NULL while the fit in force has too few cases that were not used to know it, and while no fit is in force, where `chosen_by` may be NULL, for a lesson with no memo, and on rows older than the column |
| `fan` | `INTEGER NULL` | How many lessons passed the text cut in the selection that chose it; NULL for a lesson with no memo and on rows older than the column |
| `matched_by_words` | `BOOLEAN NULL` | Whether the match score came from shared words alone, with no vector for the request or the lesson yet; NULL as `fan` |
| `calibration_id` | `BIGINT NULL` | FK → `memory.lesson_use_calibrations(id)` ON DELETE SET NULL; NULL on rows since `20261231237000`. The attempt in `decision_attempt` says what decided |
| `lesson_revision` | `INTEGER NULL` | The revision whose words the request carried, read from the request (`20261231236600`). `item_text` holds those words, not the lesson's newest text. NULL when they match no known revision, and on older rows |
| `given_at` | `TEXT NULL` | `prompt` or `step`: whether the lesson came with a prompt or after a tool step, read from the request |
| `decision_known` | `BOOLEAN NULL` | true: exactly one decision (`decision_attempt`) sent these very words for this place with this `chance`. false: no decision was involved (chance 1), or nobody can tell which. NULL: a row from before the column. A fit or a delivery check reads only true |

**Indexes:** `idx_supplied_items_request` (`request_id`), `idx_supplied_items_session_supplied`
(`session_id, supplied_at`), `idx_supplied_items_lesson` (`lesson_id`, partial), `idx_supplied_items_thread`
(`thread_id`, partial), `idx_supplied_items_supplied_at` (`supplied_at`).

### `memory.lesson_selection_fits`

Added in `20261231237000_lesson_selection_fits.sql` (#717). One row per fit of the model that selects lessons,
those that lost included. Written by the supply-verdict pass (`supply_verdict/selection_fit.rs`,
`store/persistence/lessons/selection.rs`). In force: the newest `activated` row of the running feature version
and of today's `gates` that was not taken back, can be used and is reached by no exclusion. `store/persistence/lesson_fits.rs` in mike-base alone
decides that; lesson supply, the fitting pass and the Decisions page all ask it.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `fitted_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | The next fit is at least an hour later |
| `exclusions_known` | `BIGINT[] NOT NULL DEFAULT '{}'` | The exclusions in force in the snapshot the evidence was read from. Any other one is new to this fit (`20270101014200`) |
| `model_digest` | `TEXT NULL` | SHA-256 of `model` as text, set by `trg_lesson_fit_digest` when the row is inserted and never again; NULL exactly when `model` is. A model that no longer matches it was changed since and is not used (`20270101014380`) |
| `known_at` | `TIMESTAMPTZ NOT NULL` | The newest receipt it could read; the same time reads the same evidence |
| `feature_version` | `INTEGER NOT NULL` | `FEATURE_VERSION` of the mike that fitted it; another version is never read |
| `manifest` | `TEXT NOT NULL` | SHA-256 over every example with its inputs, target, chance and receipt revision |
| `decision` | `TEXT NOT NULL` | `activated` (put in force when it was made), `kept_what_runs`, `took_back` or `too_little`. `candidate` was a trial before a fit came in force; nothing writes it now |
| `gates` | `INTEGER NOT NULL DEFAULT 0` | The number of the rules and the model format the row was made under (`20270101014400`). Only today's is loaded, and an activated row that has one must have `confirmed_at` |
| `waits_for` | `TEXT NULL` | Not written now. What a candidate still had to show |
| `confirmed_at` | `TIMESTAMPTZ NULL` | When the fit came in force |
| `reason` | `TEXT NOT NULL` | Why, in one sentence |
| `compared_with_id` | `BIGINT NULL` | The fit in force at that time |
| `model` | `JSONB NULL` | `features`, the weights of `applicable` and `used`, `priors`, `cuts`; NULL only for `too_little` |
| `report` | `JSONB NOT NULL` | `train` and `test` with dates and counts, and what was left out. `held_out`: on the newest cases, how many lessons the fit was right on, how many what ran until then was, how many one answer for all would be, and what it gained. `in_use`: the same for the fits that were in force, on sessions they did not learn from. `learning_curve`: up to three steps (25, 50 and 100 percent of the sessions it could learn from, oldest results first), all tested on the same newer cases; a step that cannot be measured says why |
| `taken_back_at`, `taken_back_why`, `taken_back_by` | `TIMESTAMPTZ`, `TEXT NULL`, `TEXT NULL` | Set together when an activated fit is taken back. `taken_back_by` (`20270101012100`) is `mike` when a newer fit took its place or a pass found harm, damage or an exclusion, and `operator` when a person did it on the decisions page |

### `memory.lesson_fit_results` (view)

Added in `20270101014400_lesson_fit_gates.sql` (#717). What came of each fit, in the words of the Decisions page:
`fit_id`, `result` (`activated`, `candidate` for a trial nothing starts now, `insufficient`, or `kept` for one that was not put in
use), `said` (why, with what a candidate waits for or why it failed) and `in_use_from`.

### `memory.lesson_selection_evidence`

Added in `20270101012100_lesson_selection_evidence.sql` (#717). One row per settled supply that a lesson fit in force was
trained on, with what its receipt said then. Written with the fit (`store_selection_fit`). It says which session families
a fit has seen (`lesson_use/standing.rs`) and which exclusions reach it (`memory.lesson_fit_sees_excluded`).

| Column | Type | Purpose |
|---|---|---|
| `fit_id` | `BIGINT` | Primary key with `item_id`, FK → `memory.lesson_selection_fits(id)` ON DELETE CASCADE |
| `item_id` | `BIGINT NOT NULL` | The supply. No foreign key, so that a deleted supply stays visible here |
| `family_id` | `BIGINT NOT NULL` | The oldest ancestor of its session |
| `revision` | `INTEGER NOT NULL` | The receipt's revision then |
| `applied`, `used` | `BOOLEAN NULL` | What it said; at least one is set |

### `memory.lesson_receipt_records`

Added in `20261231237000_lesson_selection_fits.sql` (#717). One row per lesson that a prompt was given and that a
receipt settled: what sessions did with it. A receipt that a verdict set by hand denies is left out. Rebuilt whole by the same pass when a newer receipt is
there, read by lesson selection (`lesson_worker/relevance.rs`) and `state.lesson_situation_reach`. What the rules
file gave and session families kept back for evaluation are left out. A lesson that a project review rewrote has
the older text's record too. Whatever orders lessons reads `memory.lesson_records_in_use` (`20270101014300`): no
record while an exclusion they did not know reaches their receipts, and none of a lesson reworded since.
`memory.lesson_receipt_basis` holds the one row that says what they were worked out from: `known_at`,
`exclusions_known` and `rebuilt_at`, written in the same statement.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT` | Primary key, FK → `memory.lessons(id)` ON DELETE CASCADE |
| `judged`, `applicable`, `told`, `used` | `INTEGER NOT NULL` | Sessions, each counted once. `judged`: a receipt that could have said either shows whether the lesson applied; `applicable`: it did. `told`: it is known whether it was followed; `used`: it was |
| `embedding_model` | `TEXT NOT NULL` | The model of the vectors |
| `applied_mean`, `applied_n` | `VECTOR(768) NULL`, `INTEGER NOT NULL` | The mean session state where it applied, and of how many supplies. A state is the mean of the supply turn's prompt vector and the three before it |
| `beside_mean`, `beside_n` | `VECTOR(768) NULL`, `INTEGER NOT NULL` | The same where it did not |
| `known_at` | `TIMESTAMPTZ NOT NULL` | The newest receipt behind it |
| `lesson_revision` | `INTEGER NOT NULL DEFAULT 0` | The revision of the lesson whose words the record is about. 0: written before this was kept, and not used |

`memory.lesson_use_calibrations` (`20261231223500`) and `memory.lesson_situations` (`20261231212400`) held the
earlier fit and situations, made from verdicts that models wrote. Only a mike older than `20261231237000` still
writes and reads them.

### `state.lesson_situation_reach` (view)

Added in `20261231212402_lesson_situation_reach.sql` (#705). One row per lesson that can be supplied by
injection (not archived, retired or expired; accepted, or raw from the operator; routed `injection`), read
by the memory review brief. Columns `lesson_id`, `supplied` (its `memory.supplied_items` rows on every
route), `used_n` and `not_used_n` on the model of record, `separation` (the cosine of its two means; 1 says
they point the same way) and `reach`: `never_supplied`; `never_used` (none used in 20 or more judged, so the rule holds it back);
`indistinct` (six or more judged and `separation` at least 0.99); `placed` for the rest, the lessons with too little history to judge included.

### `memory.standing_lessons_seen`

Added in `20261229100100_standing_lessons_seen.sql` (issue #576). One row per session: the lessons its
own captured requests carried in the standing rules file block (`.claude/rules/mike-lessons.md`, heading
`… — lessons mike learned for this project`, then one `[lesson:N rev:M]` line per lesson). Written by
`lesson_delivery/supplied.rs` from the capture task (`standing_file.rs` reads the ids; SQL
`store/persistence/supplied_items/record_standing_seen.sql`). A later request that carries ids the row does
not hold adds them (a union); one that carries only held ids writes nothing. Read by `record_standing.sql`,
which records a `standing` supplied item only for a lesson in the turn's session's row.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT PRIMARY KEY` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `first_request_id` | `BIGINT NOT NULL` | The first captured request that carried the block |
| `lesson_ids` | `BIGINT[] NOT NULL` | The lesson ids carried, sorted and distinct |
| `seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the first request carrying the block was captured |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When a later request last added ids |

### `memory.supplied_item_verdicts`

Added in the same migration. One verdict per supplied item from the overnight pass
(`judge_worker/supply_verdict/`, lease `supply_verdict`, behind the `judge_lessons` toggle, inside the
`judge_lessons.quiet_*` window and only while no primary request came in during the idle period, up to 25
items a tick every 10 minutes, model `judge_lessons.model`, LLM role `judge_worker`). An item is judged once
its turn closed 30 minutes ago and its next genuine message is resolved, within 14 days of the supply.
`used`: the turn followed it; `came_back`: it was followed and the operator corrected the turn on what it
covers; `corrected_anyway`: it applied, was not followed, and the operator corrected the turn on it;
`ignored`: it applied and was not followed; `not_applicable`: what it covers did not come up, which counts
neither for nor against a lesson. `/api/supplied-items/figures` counts the last two as a cost
(`bytes_ignored`). Verdicts from before 2026-11-25 use `ignored` for both.
`input_text` is the exact message sent to the model. `hand_verdict`, `hand_checked_by` and
`hand_checked_at` hold a person's check of the weekly sample (`GET /api/supplied-items/hand-check?week=`,
100 to 200 verdicts of that week chosen by `md5(id || week)`, with the agreement rate; written by
`POST /api/supplied-items/{id}/hand-check`).

| Column | Type | Purpose |
|---|---|---|
| `supplied_item_id` | `BIGINT PRIMARY KEY` | FK → `memory.supplied_items(id)` ON DELETE CASCADE |
| `verdict` | `TEXT NOT NULL` | CHECK `IN ('used', 'came_back', 'corrected_anyway', 'ignored', 'not_applicable')` |
| `rationale`, `evidence` | `TEXT NOT NULL` | The model's reason and the words that decided it |
| `model`, `input_text` | `TEXT NOT NULL` | The model and the exact input; `model` is `card_thread_call` when the session's own call on the card's thread decided a card `used` and no model was asked (#832), and `evidence` is then that call; it is `recall_tag` for a topic row whose session asked for the topic (#730), and `lesson_receipt` when `decisions.lesson_receipts` had settled the item (#718) |
| `judged_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Set again when the verdict is replaced |
| `question_set` | `TEXT NULL` | The decision model's question set that wrote the verdict (`supply_verdict_v6` now, `supply_verdict_program_v2` for a turn a launcher opened; `supply_verdict_v5` and `supply_verdict_program_v1` asked the same questions but showed what the turn judge had said, and are not asked again); NULL for the model judge, for `lesson_receipt`, for `card_thread_call` and for `recall_tag`. Added by `20261230100000` (#678), which marked earlier Jev rows `supply_verdict_v4` from 2026-12-10 20:16 UTC and `supply_verdict_v3` before. The supply-verdict pass judges a Jev verdict under an older set again and replaces it, unless it has a hand verdict |
| `hand_verdict` | `TEXT NULL` | Same CHECK set; NULL exactly when `hand_checked_at` is |
| `hand_checked_by`, `hand_checked_at` | `TEXT`, `TIMESTAMPTZ` | Who checked and when |
| `decision_attempt` | `UUID NULL` | `decisions.attempts.id` of the decision that wrote the verdict (#718, `20261231236200`); NULL for the model judge and for older rows |

Verdicts by mike's own model (`model` starts with `local/`) are kept and count nowhere (#1126): it judged
1 of 363 supplies as used, where the model before it judged 69 of 336. Since #718 no other model's verdict
retires, trims or counts a lesson either, nor does a check by hand: retiring, trimming, a lesson's counts,
the project review and `mike decisions replay --point lesson_supply` read
`decisions.independent_supply_verdicts`. Lists of supplied items and the counts of verdicts written still
show every verdict.

**Indexes:** `idx_supplied_item_verdicts_judged_at` (`judged_at`).

### `memory.lesson_verdicts` (view)

Legacy, from `20261231235400`: no code reads it. The project review and `retire_by_outcome.sql` read
`decisions.independent_supply_verdicts` (#718). Do not build on it: it has the verdicts of models and checks
by hand, and its `disputes` rests on them. One row for each judged supply of a lesson, without the verdicts
of mike's own model.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id`, `session_id`, `supplied_item_id`, `judged_at` | | The supply and when it was judged |
| `label` | `TEXT` | The hand verdict, else the verdict |
| `followed`, `corrected` | `BOOLEAN` | Independent: `came_back` is both, `used` only followed, `corrected_anyway` only corrected |
| `by_hand` | `BOOLEAN` | A person checked it |
| `let_through` | `BOOLEAN` | The lesson was sent as an experiment (`chance` below 1) |
| `of_current_text` | `BOOLEAN` | The text supplied is the lesson's text now |
| `disputes` | `BOOLEAN` | A `came_back` that a person checked, or that Claude or mike's code gave with the words it rests on |
| `evidence` | `TEXT` | Those words, as the judge quoted them |

### `memory.lessons_of_people` (view) and `memory.lesson_authors(ids)`

`lessons_of_people` (`lesson_id`, `shown_by`) lists the lessons a person stands behind and what shows it:
`directive`, `approved` (a `lesson_decision` by the operator in `config.change_log`) or `said` (the text stands
word for word in the operator's prompt of the source turn). The function `memory.lesson_authors(bigint[])` returns
`lesson_id` and `author` for the ids it is given: `person` when the view has the lesson or a text it was rewritten
from, `not_recorded` when it has the source `operator` with no session and no turn, else `generated`. Only a
generated lesson is reworded, withdrawn or retired by outcome.

---

















### `memory.session_embeddings`

Added in migration `20260901000001_session_embeddings.sql`. One vector per session with embedded turns.
Until the session judge writes a narrative overview, the vector is the L2-normalised mean of the session's
`memory.operator_turn_chunks` embeddings made by the configured `embedding.model` (`source = 'centroid'`; chunks
from any other model are left out); once an overview exists, the vector is the overview's own embedding
(`source = 'overview'`). Both live in the same 768-dim space of the configured `embedding.model`, and the
similarity reads (nearest sessions, pairwise, the project graph) compare only vectors with the same
`embedding_model`. The session judge does not read `embedding`: it picks its reference sessions by `centroid`.
Keyed on `session_id uuid`, referencing `sessions.sessions(session_uuid)` — not the bigint surrogate `id`
every other `memory.*` table FKs against — because every caller (the embed worker sweep, the two
embedding-graph REST routes, the session judge) already holds the session's UUID.

Staleness rule (enforced in Rust by `PersistHandle::list_sessions_needing_embedding`, not by a DB
constraint): a session with a chunk mark is **missing** when it has an overview or a chunk from the current
model and no row here, **stale** when its row's `source_updated_at` is older than `GREATEST` of the session's
`memory.session_chunk_marks.chunks_embedded_at` and `sessions.sessions.overview_generated_at`, and **from
another model** when its row's `embedding_model` is not the current one. The sweep rebuilds a row from another
model from the overview or the current model's chunks, and deletes it when the session has neither.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `UUID PRIMARY KEY` | FK → `sessions.sessions(session_uuid)` ON DELETE CASCADE |
| `embedding` | `vector(768) NOT NULL` | 768-dim embedding (the configured `embedding.model`) |
| `embedding_model` | `TEXT NOT NULL` | Model identifier |
| `source` | `TEXT NOT NULL` | `CHECK (source IN ('overview', 'centroid'))` |
| `chunk_count` | `INTEGER NOT NULL DEFAULT 0` | How many of the session's turn chunks were on the current model when this row was written |
| `source_updated_at` | `TIMESTAMPTZ NOT NULL` | Timestamp of the source content this vector reflects — drives the staleness rule |
| `embedded_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When this row was last written |
| `centroid` | `vector(768) NULL` | The L2-normalised mean of the session's turn chunks on `embedding_model`, written with every row whatever its `source`; NULL while the session has no such chunk. `nearest_sessions_by_centroid` compares it, so the session judge's reference sessions are picked by the work and never by an overview another judge wrote. Rows from before `20261231228000` get it from the vector sweep, with no embedding call. An earlier build replaces a row's vector and leaves its `centroid` as it was |

**Indexes:**
- `idx_session_embeddings_hnsw`: `embedding vector_cosine_ops` HNSW m=16 ef=64 — cosine ANN recall

### `memory.session_chunk_marks`

Added in migration `20261102370000_session_chunk_marks.sql`. One row per session with embedded turn
chunks: the newest chunk `embedded_at`, so the session embedding sweep reads one narrow row per session
instead of aggregating every chunk on each pass. The statement-level trigger
`trg_operator_turn_chunks_mark_session` on `memory.operator_turn_chunks` inserts or advances it for every
chunk writer; it never moves backwards. `session_chunk_centroid` reports this value as the newest chunk
time, so the sweep records exactly what the staleness rule compares against.

`trg_session_chunk_marks_row_changed` (`20261120167510_session_embedding_sources_row_changed.sql`) publishes `{table: "session_embedding_sources", id: <session id>, session_id: <session uuid>, op}` on `proxy.row_changed` when a mark is inserted or advanced (once per embedded turn; an upsert that would move it backwards updates nothing and stays silent). With `trg_session_overviews_row_changed` it is the notice the session vector sweep waits for after a pass that found no session owing a vector.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT PRIMARY KEY` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `chunks_embedded_at` | `TIMESTAMPTZ NOT NULL` | Newest `embedded_at` among the session's turn chunks |

---

### `memory.project_embeddings`

Added in migration `20260901000001_session_embeddings.sql`. One row per project: the L2-normalised mean of
the project's `memory.session_embeddings` from the current `embedding.model`, with `session_count`. Recomputed by
`PersistHandle::refresh_project_centroids` (one set-based `INSERT ... SELECT ... ON CONFLICT DO UPDATE`) for any
project whose newest current-model session vector is newer than this row, whose row is from another model, or
that has none yet; the same statement deletes a row from another model whose project has no current-model
session vector. `sibling_projects` compares only rows with the same `embedding_model`.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT PRIMARY KEY` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `embedding` | `vector(768) NOT NULL` | 768-dim centroid embedding |
| `embedding_model` | `TEXT NOT NULL` | Model identifier |
| `session_count` | `INTEGER NOT NULL` | Sessions the centroid was computed over |
| `embedded_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When this row was last written |

**Indexes:**
- `idx_project_embeddings_hnsw`: `embedding vector_cosine_ops` HNSW m=16 ef=64 — cosine ANN recall

---

### `memory.session_knowledge`

Added in migration `20260901000001_session_embeddings.sql`. One row per judged session: the session judge's
extracted topics and durable learnings, replaced (not appended) on every judge run — this is where session
learnings live for display. **Never copied into `memory.lessons`**: `list_injectable_lessons`
(`lesson_relations.rs`) injects every non-archived lesson stage into future prompts on the project, and this
content is machine-derived, not operator/agent-authored. `topics`, `learnings` and `related_session_ids` are
denormalised arrays (judge-authored display strings and soft session references, never individually
filtered/sorted/joined on) — the same rationale as `memory.operator_turns.tools_used` etc.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `UUID PRIMARY KEY` | FK → `sessions.sessions(session_uuid)` ON DELETE CASCADE |
| `topics` | `TEXT[] NOT NULL DEFAULT '{}'` | Three to five short labels |
| `learnings` | `TEXT[] NOT NULL DEFAULT '{}'` | Zero to five durable claims the session established, learned or corrected |
| `related_session_ids` | `UUID[] NOT NULL DEFAULT '{}'` | The neighbour sessions the judge was shown while writing this row |
| `related_by` | `TEXT NULL` | How they were picked: `centroid` (nearest by `memory.session_embeddings.centroid`; the list can still be empty) or `none` (the session-end judge, which is shown no other session). NULL when an earlier build made the verdict; a row an earlier build wrote again keeps the mark it had |
| `verdict_id` | `BIGINT NULL` | FK → `session_judges.verdicts(id)` ON DELETE SET NULL |
| `generated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_session_knowledge_verdict_id`: `verdict_id` (BTree)

---

### `memory.knowledge_documents`

Added in `20260920000008_project_knowledge.sql`. One row per file path the collector has reported under a
`memory.knowledge_sources` root; the row is the document's identity across revisions. A complete scan
(`store/persistence/project_knowledge/documents.rs`, `POST /api/knowledge/sources/{id}/scan`) inserts or
un-deletes a row per reported path, appends a `memory.knowledge_revisions` row when the content, title,
kind, status or metadata changed (`ingest.sql`, ignoring `source_git_commit` and `source_worktree_dirty`)
and points `current_revision` at it, and soft-deletes rows whose path the scan did not report. Read by
`read.sql`, `search.sql` and `guidance.sql` (`GET /api/knowledge/read` / MCP `read_project_knowledge`,
`GET /api/knowledge/search` / MCP `search_project_knowledge`), the `memory.knowledge_embedding_sources_v`
view and `machine_merge.rs`.

| Column | Type | Purpose |
|---|---|---|
| `document_uuid` | `UUID PRIMARY KEY DEFAULT gen_random_uuid()` | |
| `source_uuid` | `UUID NOT NULL` | FK → `memory.knowledge_sources(source_uuid)` (NO ACTION) |
| `relative_path` | `TEXT NOT NULL` | Path under the source root |
| `current_revision` | `BIGINT NULL` | The newest revision; see the deferred FK below |
| `deleted_at` | `TIMESTAMPTZ NULL` | Set when a complete scan no longer reports the path; cleared when it reappears |

**Constraints:**
- UNIQUE `(source_uuid, relative_path)`
- `knowledge_current_revision`: FK `(document_uuid, current_revision)` → `memory.knowledge_revisions(document_uuid, id)` DEFERRABLE INITIALLY DEFERRED, so a revision can be inserted and pointed at in one transaction

**Indexes:**
- `knowledge_documents_source`: `(source_uuid, deleted_at)` (BTree)

---

### `memory.knowledge_revisions`

Added in `20260920000008_project_knowledge.sql`. Immutable full source text and metadata of one observed
version of a `memory.knowledge_documents` row; search results refer to these revisions, and generated OKF
bundles are not original sources. Appended by `ingest.sql` (see `memory.knowledge_documents`). The `artifact`
rows of `memory.knowledge_embedding_sources_v` are keyed by revision id, so a new revision is a new
embedding source. Read by `read.sql`, `search.sql`, `guidance.sql`, the view `memory.knowledge_body_artifact_v` and
`machine_merge.rs`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `document_uuid` | `UUID NOT NULL` | FK → `memory.knowledge_documents(document_uuid)` (NO ACTION) |
| `title` | `TEXT NOT NULL` | |
| `body` | `TEXT NOT NULL` | Full source text, stored whole |
| `content_hash` | `TEXT NOT NULL` | The collector's hash of the content; a changed hash is a new revision |
| `kind` | `TEXT NOT NULL` | |
| `status` | `TEXT NOT NULL DEFAULT 'unknown'` | |
| `metadata` | `JSONB NOT NULL DEFAULT '{}'` | |
| `observed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `search_tsv` | `TSVECTOR GENERATED ALWAYS AS (to_tsvector('english', title \|\| ' ' \|\| body)) STORED` | Kept for `ts_rank_cd` in `search.sql` |

**Constraints:**
- UNIQUE `(document_uuid, id)` — the target of the deferred `knowledge_current_revision` FK

**Indexes:**
- `idx_knowledge_revisions_search_tsv`: `search_tsv` (GIN), created concurrently by `20261110110001_knowledge_revisions_search_index.sql`. The search now asks the index for matching revisions and joins them back by id, so the index reads the stored vectors and not the bodies. An earlier index of the same kind, `knowledge_revision_search` (338 MB, unusable behind the OR in the then-current `search.sql`), was dropped by `20260930010100_drop_knowledge_revision_search.sql`.

---

### `memory.knowledge_kinds`

Added in `20261115070000_knowledge_items.sql`. One row per kind of project knowledge that is embedded; adding
a row and its watches makes a new kind part of the system without a code change. Since
`20261115140000_knowledge_kind_definitions.sql` a kind is defined, changed and deleted through
`memory.define_knowledge_kind`, `memory.update_knowledge_kind` and `memory.delete_knowledge_kind` (inspect routes
`/api/knowledge/kinds*`, see [`PROJECT_KNOWLEDGE.md`](PROJECT_KNOWLEDGE.md#knowledge-kinds)); they refuse a bad
definition with SQLSTATE `MK400` and a message naming the field. `memory.knowledge_kind_stats()` returns per
kind the items, embedded, waiting and failed counts, the newest error and the oldest waiting `ready_at`.

| Column | Type | Purpose |
|---|---|---|
| `kind` | `TEXT PRIMARY KEY` | `^[a-z][a-z0-9_]{0,39}$` |
| `body_view` | `TEXT NOT NULL` | A view returning `source_id, project_id, reference, label, name, body`; `memory.knowledge_item_bodies(kind, ids)` reads it by id |
| `settle_secs` | `INTEGER NOT NULL DEFAULT 0` | Delay after each change before the item is embedded (600 for `thread`) |
| `enabled` | `BOOLEAN NOT NULL DEFAULT true` | A disabled kind's watches do nothing and the sweep skips its items |
| `built_in` | `BOOLEAN NOT NULL DEFAULT false` | True for the eleven kinds `20261115070000` inserts and for `work_thread` (`20261231228000`); they cannot be deleted |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `label` | `TEXT NOT NULL` | Display name (`20261115140000`; backfilled with `kind`); for a generated view also the label of every item |
| `description` | `TEXT NULL` | |
| `generated_view` | `BOOLEAN NOT NULL DEFAULT false` | True when `memory.define_knowledge_kind` created `body_view` from the columns below |
| `source_table`, `key_column`, `title_column`, `body_columns`, `project_column` | `TEXT` / `TEXT[]` NULL | Set exactly when `generated_view` (CHECK `knowledge_kinds_definition_shape_check`, which also refuses a built-in generated view) |

The body views are `memory.knowledge_body_<kind>_v`; a generated one is dropped with its kind.

---

### `memory.knowledge_kind_watches`

Added in `20261115070000`. A table whose writes change items of a kind. `memory.attach_knowledge_watch(id)`
validates the names and creates the row trigger `trg_knowledge_item_<id>` running
`memory.track_knowledge_item()`; `memory.detach_knowledge_watch(id)` drops it.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key; names the trigger |
| `kind` | `TEXT NOT NULL` | FK → `memory.knowledge_kinds(kind)` ON DELETE CASCADE |
| `watched_table` | `TEXT NOT NULL` | Schema-qualified table |
| `key_column` | `TEXT NOT NULL` | Column holding the item's `source_id`, or the value matched through `via_*` |
| `update_columns` | `TEXT[] NOT NULL DEFAULT '{}'` | Columns whose update marks the item; empty means inserts and deletes only |
| `via_table`, `via_match_column`, `via_key_column` | `TEXT NULL` | All or none: `key_column` is matched against `via_table.via_match_column`, whose `via_key_column` is the `source_id` (a verdict's turn to its live verdicts, a learning's session uuid to the session id) |

UNIQUE `(kind, watched_table, key_column)`.

---

### `memory.knowledge_items`

Added in `20261115070000`. One row per embeddable source, kept by the watch triggers: an insert or a watched
update of a source that the kind's view still lists upserts the item with `needs_embedding` and
`ready_at = now() + settle_secs`; a source the view no longer lists loses its item, and its embedding with
it. The sweep (`pending_embeddings.sql`) reads only waiting, due items through `idx_knowledge_items_waiting`,
reads their text from the kind's view by id, and `save_knowledge_embeddings`
(`store/persistence/project_knowledge/items.rs`) clears `needs_embedding` unless the item changed again
while it was embedded. `memory.reconcile_knowledge_items(kind)` adds items a trigger missed and requeues items whose source is
gone or moved project, in one statement that reads the kind's view once (`20261120160002`; it plans with
`random_page_cost = 4`, since a full diff reads every source row); the sweep's leader runs it once per
enabled kind, each kind its own statement, when it takes the lease and then daily. Statement-level triggers `trg_knowledge_items_row_changed_insert` and `_update` (`20261130100000`) send one
`proxy.row_changed` notice (table `knowledge_items`, id the highest waiting item) for a statement that leaves an item
waiting; the sweep reads `pending_embeddings.sql` again only after that notice or once the next waiting `ready_at` passes.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `kind` | `TEXT NOT NULL` | FK → `memory.knowledge_kinds(kind)` ON DELETE CASCADE |
| `source_id` | `BIGINT NOT NULL` | The source row's id in the kind's view; UNIQUE with `kind` |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` ON DELETE SET NULL; from the view |
| `needs_embedding` | `BOOLEAN NOT NULL DEFAULT true` | |
| `ready_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Not embedded before this time: settle time, or the retry backoff after a failure |
| `attempts` | `INTEGER NOT NULL DEFAULT 0` | Failed attempts since the last change; past 10 a `[permanent]` error stops retrying |
| `last_error` | `TEXT NULL` | |
| `last_error_at` | `TIMESTAMPTZ NULL` | When `last_error` was recorded (`20261115140000`); NULL for earlier errors |
| `model_key` | `TEXT NULL` | The embedder last tried; when the configured key differs, the sweep marks the item once |
| `changed_at` | `TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()` | Last change; a save or failure older than this leaves the item waiting |

**Indexes:**
- `idx_knowledge_items_waiting`: `(ready_at, id) WHERE needs_embedding` — the sweep's only read
- `idx_knowledge_items_failed`: `kind WHERE last_error IS NOT NULL`
- `idx_knowledge_items_project`: `project_id` — the per-project health count
- `idx_knowledge_items_kind_project`: `(kind, project_id, changed_at DESC)` (`20261115140000`) — the newest items of a kind in a project

---

### `memory.knowledge_embedding_state`

Created in `20260920000010_knowledge_embeddings.sql`; keyed by `(source_kind, source_id)` since
`20261102210000_knowledge_embedding_typed_sources.sql`; linked to `memory.knowledge_items` by `item_id` since
`20261115070000`, which also moved retry bookkeeping to the item and dropped the kind CHECK (the kind is now
an FK to `memory.knowledge_kinds`). One row per item that has vectors, written with its
`memory.knowledge_embedding_chunks` by `save_knowledge_embeddings`. Deleting a row puts its item back to
waiting (`trg_knowledge_embedding_state_requeue`). `search.sql`, `guidance.sql` and `rerank_passages.sql`
join it for semantic search (`guidance.sql` and `rerank_passages.sql` by `reference`, for every kind; `search.sql` reads
every kind that is not built in through one arm over `name`, `label` and `search_tsv`); the health reads (`embedding_health_all.sql`, `embedding_health_project.sql`)
count items and their embeddings per model.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `item_id` | `BIGINT NOT NULL` | FK → `memory.knowledge_items(id)` ON DELETE CASCADE; UNIQUE |
| `source_kind` | `TEXT NOT NULL` | FK → `memory.knowledge_kinds(kind)` ON DELETE CASCADE |
| `source_id` | `BIGINT NOT NULL` | The item's `source_id` |
| `model_key` | `TEXT NOT NULL` | The embedder the vectors came from |
| `completed_at` | `TIMESTAMPTZ NULL` | When the vectors were written |
| `reference`, `project_id` | `TEXT`, `BIGINT` | Filled from the kind's view by `trg_knowledge_embedding_state_scope` |
| `name`, `label` | `TEXT NULL` | The item's title and label (`20261115140000`) |
| `search_tsv` | `TSVECTOR NULL` | Header and body text vector, written when the item is embedded and only for kinds that are not built in |
| `attempts`, `next_attempt_at`, `last_error`, `source_updated_at`, `source_seq`, `source_hash` | | Kept from before `20261115070000`; no longer written |

**Indexes:**
- `knowledge_embedding_state_source_key`: UNIQUE `(source_kind, source_id)` (BTree)
- `idx_knowledge_embedding_state_failed`: `model_key WHERE last_error IS NOT NULL` (BTree partial, `20261102410001`) — the capped failure count
- `idx_knowledge_embedding_state_ready`: `model_key WHERE completed_at IS NOT NULL` (BTree partial, `20261102410002`) — the capped ready count after a model change
- `idx_knowledge_embedding_state_reference`: `reference` (BTree, `20261115140000`) — the join of `guidance.sql`, `rerank_passages.sql` and the generic search arm
- `idx_knowledge_embedding_state_search_tsv`: `search_tsv` (GIN, `20261115140000`)

---

### `memory.knowledge_upkeep`

Created in `20261127021500_knowledge_upkeep.sql`. One row (`id = 1`): when the knowledge sweep last
reconciled every knowledge kind with its source, on any machine. `reconcile_knowledge_items` writes it; the
sweep reads it when its clock in memory is empty or expired (a new process, or a machine the
`knowledge_embedding` lease has just moved to) and skips the reconcile while it is under 24 hours old.

| Column | Type | Notes |
|---|---|---|
| `id` | `SMALLINT` | PK, `CHECK (id = 1)` |
| `reconciled_at` | `TIMESTAMPTZ` | Time of the last full reconcile |

---

### `memory.knowledge_embedding_chunks`

Added in `20260920000010_knowledge_embeddings.sql`; re-keyed from `(reference, ordinal)` to
`(state_id, ordinal)` by `20261102210000_knowledge_embedding_typed_sources.sql`. The chunked text and vector
of one embedded source, written with its `memory.knowledge_embedding_state` row by
`save_knowledge_embeddings` and replaced whole when the source is re-embedded. Read by `search.sql` and
`guidance.sql` for semantic project-knowledge search.

| Column | Type | Purpose |
|---|---|---|
| `state_id` | `BIGINT NOT NULL` | FK → `memory.knowledge_embedding_state(id)` ON DELETE CASCADE |
| `ordinal` | `INTEGER NOT NULL` | Chunk position within the source |
| `body` | `TEXT NOT NULL` | The chunk's text |
| `embedding` | `public.vector(768) NOT NULL` | |

**Primary key:** `(state_id, ordinal)`.

**Indexes:**
- `idx_knowledge_embedding_chunks_embedding`: `embedding vector_cosine_ops` HNSW m=16 ef=64 (`20261109100001`) — nearest-first chunk search in `search.sql`, which reads the nearest 200 chunks of the project (with `kind=`, the nearest 200 of the wanted kinds, compared one by one without the index, unless the nearest 1,000 of all projects already hold them) with pgvector's iterative scan and keeps only references within a window of the best score and at or above a floor, both chosen by the embedding model (`score_floor_for` in `analysis/embeddings/prefixes.rs`: `nomic-embed-text*` floor 0.60 window 0.08, `embeddinggemma*` floor 0.45 window 0.12, any other model floor 0.0 window 1.0, which cuts nothing)

---





### `memory.search_events`

Added in `20261109140000_search_events.sql`; `20261110120000_search_events_conversation_and_text_search.sql`
widened the `tool` check to the four tools below. One row per `search_project_knowledge`,
`recall_similar_turns`, `search_session_content` or `find_text` call, written after the answer is built by a
task spawned on `AppState.tracker` (`search_events/record.rs` and `search_events/lookups.rs`; SQL
`store/persistence/search_events/record.sql`), which then sets the asking session and request
(`store/persistence/search_events/attribute_callers.sql`). The
`search_events` worker (`search_events/worker.rs`, lease role `search_events_used`) attributes open rows again
and fills the used columns with `store/persistence/search_events/mark_used.sql`. Deleting a session deletes the events attributed
to it; one whose asking session is not known stays.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `caller_session_uuid` | `UUID NULL` | The session id the caller sent: the one its process started with, which is not the asking session after a resume (`20261231221000_search_events_keep_the_callers_id.sql`, #831) |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE; the session that asked, worked out by `search_events/attribute_callers.sql`; NULL while none is known |
| `request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request whose response emitted the calling `tools.uses` row, else the newest request of the process's sessions that ran in the 10 minutes before the search, else one stamped up to 2 seconds after it, because two machines' clocks can differ (#1072) |
| `tool` | `TEXT NOT NULL` | CHECK `IN ('search_project_knowledge', 'recall_similar_turns', 'search_session_content', 'find_text')` |
| `query` | `TEXT NOT NULL` | The query as sent, `''` when browsing; the needle for `find_text` |
| `kind_filter` | `TEXT NULL` | The `kind` argument of a knowledge search |
| `returned` | `JSONB NOT NULL DEFAULT '[]'` | Array, in the order the caller saw it, of `{reference, score, rerank_score?}`; `score` is the plain fused rank (knowledge) or rank (turns). `search_session_content` stores `{reference: "session:<uuid>", matches: <n>}` per session; `find_text` stores `{reference: "request:<id>"}` per distinct request with a match, at most 50 |
| `rerank_state` | `TEXT NOT NULL` | CHECK `IN ('reranked', 'loading', 'off', 'unavailable')`, as in the answer's `rerank.state` |
| `decided_as` | `UUID` | The search as the decision about its order names it (`decisions.opportunities.subject_key` is `search:<decided_as>`); NULL when no fitted model was in force for the order. Added by `20270101005000_retrieval_learning_sources.sql` |
| `used_references` | `TEXT[] NOT NULL DEFAULT '{}'` | Returned references the same session read with `read_project_knowledge` or `get_operator_turn`, or named in a turn's final reply, from the request after the search through the fifth following operator turn; a returned `session:<uuid>` or `request:<id>` counts when a later call names that session id or request id |
| `used_checked_at` | `TIMESTAMPTZ NULL` | When the worker last evaluated the row; open rows are taken oldest-checked first |
| `used_final_at` | `TIMESTAMPTZ NULL` | Set when the five following turns have closed or the row is a day old; the used columns no longer change |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the search was asked, before it ran |

**Indexes:**
- `idx_search_events_session`: `session_id WHERE session_id IS NOT NULL` (BTree partial) — the cascade from `sessions.sessions`
- `idx_search_events_request`: `request_id WHERE request_id IS NOT NULL` (BTree partial) — the `SET NULL` from `requests.requests`
- `idx_search_events_open`: `(used_checked_at NULLS FIRST, created_at) WHERE used_final_at IS NULL AND session_id IS NOT NULL AND request_id IS NOT NULL` (BTree partial) — the worker's batch
- `idx_search_events_unsettled`: `created_at WHERE used_final_at IS NULL` (BTree partial) — the open rows whose session is worked out again
- `idx_search_events_caller`: `(caller_session_uuid, created_at) WHERE caller_session_uuid IS NOT NULL` (BTree partial) — which lookup a captured call belongs to

---

### `memory.search_grades`

Added in `20261109185000_search_grades.sql`. One row per graded `search_project_knowledge` event, written by
the `rerank_nightly` worker (`rerank_nightly/grade.rs`; SQL `store/persistence/search_grades/`). Deleting
an event deletes its grade.

| Column | Type | Purpose |
|---|---|---|
| `event_id` | `BIGINT` | Primary key and FK → `memory.search_events(id)` ON DELETE CASCADE |
| `graded_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | The tuner reads the grades of the last 14 days |
| `candidates` | `JSONB NOT NULL` | CHECK array. Plain order: `{reference, kind, lexical, semantic, rerank_score\|null}` |
| `used_references` | `TEXT[] NOT NULL` | Copy of the event's used references |
| `plain_positions` | `INT[] NOT NULL` | 1-based position of each used reference in plain order, 0 = not among the candidates; same length as `used_references` |
| `reranked_positions` | `INT[] NOT NULL` | The same after the top `rerank.candidates` are reordered by `rerank_score` |
| `first_ten` | `JSONB NOT NULL DEFAULT '[]'` | CHECK array. The first ten results the search returned, in order: `{reference, position, query_score\|null, turn_score\|null, relevant\|null}` (`20261111170600_search_grades_all.sql`) |
| `turn_prompt` | `TEXT NULL` | The asking turn's `user_prompt`; NULL when the request belongs to no turn |
| `relevant_references` | `TEXT[] NOT NULL DEFAULT '{}'` | The `first_ten` references graded relevant; a ranking change that would lose them from the top five is not kept |
| `grader` | `SMALLINT NOT NULL DEFAULT 1` | Version of the grader that wrote the row (`20261202190000_search_grades_grader.sql`). 1: a first-ten result was scored only when the re-run found it; 2: each is scored from its own text. A row below the worker's version is graded again |

**Indexes:** `idx_search_grades_graded_at`: `(graded_at)` (BTree) — the tuner's 14-day read.

### `memory.search_tuning_runs`

Added in `20261109185000_search_grades.sql`. One row per ranking setting the overnight tuner tried in a run
(the kept change, or the best rejected candidate).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `ran_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | A run since the start of the current quiet window means tuned today |
| `setting_key` | `TEXT NOT NULL` | A `search.ranking.*` key |
| `before`, `after` | `JSONB NOT NULL` | Setting value before, and the candidate value |
| `score_before`, `score_after` | `DOUBLE PRECISION NOT NULL` | Share of used references in the top 5 |
| `graded_events` | `INT NOT NULL` | Graded searches measured |
| `kept` | `BOOLEAN NOT NULL` | Written as a setting (source `rerank_tuner`) |
| `reason` | `TEXT NOT NULL` | Why it was kept or rejected |

**Indexes:** `idx_search_tuning_runs_ran_at`: `(ran_at)` (BTree) — the tuned-today check.

### `memory.lesson_pair_candidates`

Added in `20261109190001_lesson_pair_candidates.sql`. A queue of lesson pairs the reranker scored as
near-duplicates, written by the `rerank_nightly` worker (`rerank_nightly/lesson_pairs.rs`,
`store/persistence/lesson_pair_candidates.rs`) among pairs within the relation detector's distance threshold
plus 0.10 (at most 0.6), 300 per project. `mike detect-lesson-relations` judges the unjudged pairs first
(`lesson_relations/reranked.rs`, highest score first, until 100 are answered or 100 are not) and sets
`judged_at` on the pairs a model answered about; the others are read again by the next run. Its distance pass
adds a pair a model found unrelated with `score` 0 and `judged_at` set, and leaves judged pairs out. Nothing in this
table is a relation, and the worker never writes `memory.lesson_relations`.

| Column | Type | Purpose |
|---|---|---|
| `lesson_a_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE; the smaller id |
| `lesson_b_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE; the larger id |
| `score` | `REAL NOT NULL` | Reranker relevance of one lesson to the other, scored both ways; the larger |
| `distance` | `DOUBLE PRECISION NOT NULL` | Cosine distance of the two embeddings when found |
| `found_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the nightly pass last scored the pair |
| `judged_at` | `TIMESTAMPTZ NULL` | When the detector handled the pair; a re-found pair keeps it |

**Constraints:** primary key `(lesson_a_id, lesson_b_id)`; `CHECK (lesson_a_id < lesson_b_id)`.

**Indexes:** `idx_lesson_pair_candidates_unjudged`: `(judged_at) WHERE judged_at IS NULL` (partial BTree) — the
detector's queue read.

---

### `memory.knowledge_sources` (machine sources)

Migration `20261115190000_knowledge_machine_sources.sql` lets a source belong to a machine instead of a
checkout: `machine_uuid` (FK → `projects.machines`) is set and `location_uuid` is NULL, enforced by a CHECK
that exactly one is set, and machine sources are unique on `(machine_uuid, name)` (partial index). The
scanner registers four per machine, rooted in the Claude home: `agents`, `rules` (plus `CLAUDE.md`),
`skills` and `agent-memory`. Their documents have no project (`memory.knowledge_body_artifact_v` LEFT JOINs
`projects.locations`, so their items and embedding state carry `project_id` NULL), and every project's
search, read and guidance include them. Each checkout also gets the built-in source `instructions`: its
`CLAUDE.md`, `AGENTS.md`, `.claude/rules/` and `.claude/agents/`, without the generated
`.claude/rules/mike-lessons.md`. `memory.share_twin_embeddings(item_ids, model_key)` serves an item from a
twin (same project, or both machine sources, same source name and `relative_path`, same title and
`content_hash`, embedded for the model) by copying the twin's chunks, so a body scanned on two machines is
embedded once; the knowledge sweep calls it on each batch before the embedder.

### `memory.knowledge_sources` (collector health columns)

The table itself was added in `20260920000008_project_knowledge.sql`: one row per explicitly registered
collector root at a `projects.locations` checkout, unique on `(location_uuid, name)`, with `generation` and
`last_scan_at` advanced only by a successful complete scan. Migration `20260922140000_knowledge_source_health.sql`
adds what the collector reports about itself. Every new column is nullable, because "the collector has not
reported yet" must read as unknown, never as healthy or failed, and the server never derives a cause from an
absent success.

| Column | Type | Purpose |
|---|---|---|
| `last_heartbeat_at` | `TIMESTAMPTZ NULL` | When the collector last reported for this source (a heartbeat, or a failure report). A report time, never an online/offline verdict |
| `last_failure_at` | `TIMESTAMPTZ NULL` | When the collector last reported an aborted scan |
| `last_failure` | `TEXT NULL` | The collector's full error text for that failure, stored whole |
| `last_failure_generation` | `BIGINT NULL` | The source's `generation` when the failure was recorded, read from the row by the server. Below `generation` means a later scan succeeded |

**Constraint:** `knowledge_sources_failure_report` — the three failure columns are all null or all set, the
text is non-blank and the generation is `>= 0`. A successful scan leaves the last failure in place as history.

Read by `PersistHandle::knowledge_project_health`, which only tests call at this commit and which returns one entry per project location with its
sources and a `lessons` object (`pending`: changes in `memory.lesson_file_changes` with no receipt at that
location for the current version, so it includes conflicted ones; `conflicted`: rows in
`memory.lesson_file_conflicts`).

### `memory.knowledge_sources` (root kinds)

Migration `20261209110011_knowledge_root_kinds.sql` derives a checkout source's root from its location, so a
moved checkout needs no rewrite of its sources.

| Column | Type | Purpose |
|---|---|---|
| `root_kind` | `TEXT NULL` | CHECK `IN ('checkout', 'claude_memory', 'absolute')` |
| `rel_root` | `TEXT NULL` | For `checkout`: the root relative to the location root; `''` is the root itself |
| `memory_base` | `TEXT NULL` | For `claude_memory`: the machine's `<claude home>/projects`; the root is `memory_base/<projects.claude_project_dir(location root)>/memory` |

An `absolute` source uses `root_path` as stored (a root outside the checkout, or a source with no location).
`root_path` is NULL for `checkout` and `claude_memory` sources and required for `absolute` ones: the CHECK
`knowledge_sources_root_path_absolute_only` holds `(root_kind = 'absolute') = (root_path IS NOT NULL)`. #664's
`20261221100005_knowledge_sources_relative_roots.sql` added it, NULLed the old rows and dropped #663's fill trigger
(`20261221100005` dropped `fill_knowledge_source_root` and `derived_knowledge_root`). The classify trigger keeps the
writer's kind when `root_path` is NULL, and clears `root_path` whenever it classifies a row as `checkout` or `claude_memory`.
`memory.knowledge_source_roots` (view: `source_uuid`,
`effective_root`) gives the root each kind resolves to. `memory.classify_knowledge_root(location, root)` works
out the kind from a row's shape; the trigger `trg_knowledge_sources_classify_root` (BEFORE INSERT OR UPDATE OF
`root_path`, `location_uuid`) runs it through `memory.classify_knowledge_source_row()` for writers that do not set
`mike.scope_writer = 'project_state'`, and the migration classified the existing rows the same way.

---

### `memory.lesson_file_changes`

Added in `20260920000009_lesson_file_sync.sql`. Transactional coalescing outbox of portable lesson
revisions, including deletion tombstones: one row per lesson, re-projected from `memory.portable_lesson_v`
by trigger `lesson_file_queue` on `memory.lessons` and `lesson_relation_file_queue` on
`memory.lesson_relations` (`memory.queue_lesson_file()`, `memory.queue_lesson_relation_file()`).
`version` increments only when the projected payload or project actually changed; a deleted lesson leaves
a payload of `{lesson_uuid, deleted: true}`. The migration seeds a row for every lesson that existed.
Filesystem delivery is acknowledged per location and version in `memory.lesson_file_receipts`. Read by
`lesson_files` (`store/persistence/project_knowledge/lesson_sync.rs`, `GET /api/knowledge/lessons`), which
hands a location every change with the version it last acknowledged; by the knowledge health read
(`health.sql`, "pending" = changes with no receipt at the current version); `project_merge.rs` re-points
`project_id` when projects merge.

| Column | Type | Purpose |
|---|---|---|
| `lesson_uuid` | `UUID PRIMARY KEY` | `memory.lessons.uuid`; no FK, so the tombstone outlives the lesson |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` (NO ACTION) |
| `version` | `BIGINT NOT NULL DEFAULT 1` | Bumped on each real change of the payload |
| `payload` | `JSONB NOT NULL` | The portable lesson document from `memory.portable_lesson_v`, or the deletion tombstone |
| `changed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `lesson_file_changes_project`: `(project_id, lesson_uuid)` (BTree)

---

### `memory.lesson_file_receipts`

Added in `20260920000009_lesson_file_sync.sql`. Which version of each lesson file a location's collector
has written to disk: one row per `(location, lesson)`, upserted by `acknowledge_lesson_files`
(`store/persistence/project_knowledge/lesson_sync.rs`, `POST /api/knowledge/lessons/ack`), which also
clears the matching `memory.lesson_file_conflicts` row. A change whose receipt is behind
`memory.lesson_file_changes.version` is pending for that location. `machine_merge.rs` moves receipts when
machines merge.

| Column | Type | Purpose |
|---|---|---|
| `location_uuid` | `UUID NOT NULL` | FK → `projects.locations(location_uuid)` (NO ACTION) |
| `lesson_uuid` | `UUID NOT NULL` | FK → `memory.lesson_file_changes(lesson_uuid)` (NO ACTION) |
| `version` | `BIGINT NOT NULL` | The `lesson_file_changes.version` the location wrote |
| `written_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Refreshed on each acknowledgement |

**Primary key:** `(location_uuid, lesson_uuid)`.

---



### `memory.lesson_file_conflicts`

Added in migration `20260922140000_knowledge_source_health.sql`. One row per `(location, lesson)` that a
collector reported as conflicting: the checkout's lesson file was edited locally while the server copy moved
on, so the collector preserved the file and wrote nothing. Nothing writes a row at this commit. `memory.lesson_file_changes` and
`memory.lesson_file_receipts` cannot express this, because only the collector sees the local edit.

| Column | Type | Purpose |
|---|---|---|
| `location_uuid` | `UUID NOT NULL` | FK → `projects.locations(location_uuid)` ON DELETE CASCADE; leads the primary key, so it is also the FK index |
| `lesson_uuid` | `UUID NOT NULL` | FK → `memory.lesson_file_changes(lesson_uuid)` ON DELETE CASCADE |
| `server_version` | `BIGINT NOT NULL` | CHECK `>= 1`; `lesson_file_changes.version` when the conflict was reported |
| `detected_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Refreshed when the same conflict is reported again |

**Primary key:** `(location_uuid, lesson_uuid)`. **Indexes:** `lesson_file_conflicts_lesson` on `lesson_uuid`
(the second FK). A row is deleted by `acknowledge_lesson_files` once the location's receipt for that lesson
reaches `server_version`.

---

### `memory.operator_turns_v`

Added in migration `20260610000004_capture_inspection_views.sql`, one of four capture-inspection views.
`memory.operator_turns` with its outcome code resolved, session/project identity joined
in, and the start request's `human_prompt` + `turn_origin` for orientation.

Columns: `id`, `session_id`, `session_uuid`, `project_id`, `project_path`, `start_request_id`,
`end_request_id`, `outcome_evidence_request_id`, `outcome`, `user_prompt`, `prompt_len` (char length of
`user_prompt`), `start_human_prompt`, `start_turn_origin`, `final_assistant_text`, `tool_call_count`,
`tool_error_count`, `weasel_findings_count`, `total_input_tokens`, `total_output_tokens`, `tools_used`,
`agents_dispatched`, `files_touched`, `classified_at`, `created_at`, `closed_at`, `embedded_at`.

Not to be confused with `mike.operator_turn_aggregates_v`/`mike.operator_turn_text_v` (Read-API views,
below) — those recompute live for the single open turn; this view always reads the base table's stored
(possibly NULL-while-open) columns directly.

---

### `memory.seat_memory_items`

Added in `20261109180000_seat_memory_items.sql`. What `memory.seat_memory(project)` returns, for
every project with seat launches, kept so knowledge search reads the seat tier through an index:
the function costs about 140 ms for the busiest project, over the read budget. Written only by
`seat_memory/refresh.sql` (the `seat_memory_index` worker), which inserts new rows, updates
changed ones and deletes rows the function no longer returns; unchanged rows are not written.
A refresh recomputes only the seat sessions with a newer launch, fleet event, closed turn or
built turn fact, together with every session of their runs (the sessions
`memory.seat_sessions_touched` returns for the previous refresh's marks), through `memory.seat_memory(uuid[])`
(about 2k blocks for a tick, against about 160k for a whole project); the worker runs one at
least every 30 minutes and a full recompute of every seat session once a day.
Read only by `search.sql` (kind `seat`). The rules for what enters the seat tier live in the
function, not here.

Columns: the function's output (`item_kind`, `source_ref`, `session_uuid`, `session_id`,
`run_id`, `seat`, `task`, `author`, `from_session`, `from_role`, `at`, `text`, `repeat_count`,
`report_filed`, `verdict_accepted`) plus `project_id` (FK → `projects.projects`, cascade),
`refreshed_at` and `search_tsv` (generated `to_tsvector('english', text)`).

**Primary key:** `(project_id, item_kind, source_ref, session_uuid)`. **Indexes:**
`idx_seat_memory_items_search_tsv` (GIN on `search_tsv`).

The same migration adds the `seat_memory_sources` row of `memory.change_generations`, bumped once
per statement by `AFTER INSERT … FOR EACH STATEMENT` triggers on `launch.launches` and
`launch.fleet_events`, and the `seat_memory_index` toggle key. The trigger on `mailbox.messages`
was dropped by migration `20261123130000`: seat memory reads mail only through an operator turn
that names the message, so inserting mail changes nothing it returns.

---

### `memory.left_out_verdicts_v`

The verdicts made from words of a turn, or of a reply to it, that `eval.population_exclusions` leaves out now (`20270101013120`, #719). Nothing is deleted: the verdict stays as the record of what was judged, and it comes back when the exclusion is withdrawn. The verdict routes, the items of an accuracy run and their review give `input_text`, `rationale` and `unmet_ask` as null with `input_is_left_out: true`, and `memory.live_corrections_v`, `memory.live_turn_verdicts_v` and the thread cards leave the verdict out, so no search, pattern, lesson or card uses it. The review of one item (`GET /api/eval/runs/{id}/items/{turn_id}/review`) withholds the turn's prompt, answer and last words, and the reply, by the same rule: `is_left_out` and `reply_is_left_out` say which, and `prompt_state`, `assistant_state` and `next_message_state` read `left_out`.

### `eval.left_out_labels_v`

The labels about a turn that `eval.population_exclusions` leaves out now, or whose reply is in such a turn (`20270101013150`, #719). A label can quote the turn, so the review of an item and `GET /api/eval/labels` then give it with `words_are_left_out: true` and without `evidence` and `note`. Of `provenance` and `verdict_snapshot` only the fields that never hold words are kept (`eval_labels/left_out.rs`). The label itself stays and counts as before, and its words come back when the exclusion is withdrawn.

### `memory.live_turn_verdicts_v`

Added in `20261109160000_session_memory_knowledge_kinds.sql`. The newest live (`mode = 'live'`) verdict
of each operator turn, by `(created_at, id)`, with the turn's `project_id`; an anti-join so a project
filter reaches `memory.operator_turns`. Read by `search.sql` (kinds `unmet_ask`, `correction`) and
`memory.knowledge_embedding_sources_v`.

Columns: `id`, `operator_turn_id`, `session_id`, `reaction`, `unmet_ask`, `rationale`, `created_at`,
`project_id`, `search_tsv` (the verdict's stored vector, appended by `20261120100000_knowledge_search_stored_tsv.sql`).

Stored search vectors (`20261120100000_knowledge_search_stored_tsv.sql` to `20261120100004_sessions_overview_tsv.sql`, one table per file so each transaction holds one table lock): the knowledge search used to derive
`to_tsvector(...)` for every candidate of five kinds, about 140 ms of a 930 ms any-word pool call. Each kind now keeps
the vector the old expression index held, indexed in its place, with the same expression, so matches and ranks are
unchanged: `memory.lessons.search_tsv`, `workspace.questions.search_tsv` (`question || ' ' || coalesce(answer, '')`,
`idx_questions_search_tsv`), `memory.turn_verdicts.search_tsv` (`unmet_ask || ' ' || rationale`,
`idx_turn_verdicts_live_search_tsv` `WHERE mode = 'live'`), `memory.session_knowledge.search_tsv`
(`memory.session_learnings_text(learnings)`, `idx_session_knowledge_search_tsv`) are generated columns;
`sessions.sessions.overview_tsv` (`idx_sessions_overview_tsv`) is kept by the trigger `sessions_overview_tsv`, which
fires only when `overview` is written, because the table takes about 120 updates per row inserted. The migration also
installs `btree_gin`, and `20261120100005_operator_turns_project_search_tsv.sql` (concurrent) adds
`idx_operator_turns_project_search_tsv`, GIN over `(project_id, search_tsv)`, so a word lookup among one project's
turns intersects the project inside the index instead of reading every project's matching turns.

The same migration adds `memory.session_learnings_text(text[])`, an immutable `array_to_string(…, E'\n')`
so session learnings can carry an expression index, and these indexes:
- `idx_turn_verdicts_live_text`: GIN over `to_tsvector('english', coalesce(unmet_ask, '') || ' ' || coalesce(rationale, ''))` `WHERE mode = 'live'`
- `idx_turn_verdicts_live_turn_newest`: `(operator_turn_id, created_at DESC, id DESC) WHERE mode = 'live'`, for the newest-verdict anti-join
- `idx_session_knowledge_learnings_text`: GIN over `to_tsvector('english', memory.session_learnings_text(learnings))`
- `idx_mailbox_messages_sent_text`: GIN over `search_tsv` `WHERE from_session_id IS NOT NULL`, for the `mail` kind

Session overviews as the `session` kind (`20261110130000_session_overview_knowledge_kind.sql` and
`20261110130001_sessions_overview_text_index.sql`): the first widens the two embedding state
constraints above and adds the view `memory.knowledge_sources_with_sessions_v`: every row of
`memory.knowledge_embedding_sources_v` plus one source per `sessions.sessions` row with a non-blank
`overview` and a project, reference `session:<session_uuid>`, `source_id` the session id, version
`overview_generated_at`. `memory.knowledge_embedding_sources_v` itself is unchanged, because builds that do not know
the `session` kind read it, and would pick session rows they cannot embed on every sweep. The search, the by-meaning
size decision (`nearest_first.sql`), the embedding coverage counts, the embedding queue (`pending_embeddings.sql`) and
the state counts of this build read the new view. The second, a `-- no-transaction` file
holding one `CREATE INDEX CONCURRENTLY`, adds `idx_sessions_overview_text`: GIN over
`to_tsvector('english', overview)` on `sessions.sessions`; without it the text match read the vector of
every session of the project (about 50 ms for 1,800 sessions). The search matches the overview text
only; the topics are in the embedded text and in the item body, not in the text index.

---

### `memory.turn_verdicts`

`trg_turn_verdicts_correction_qualifications_row_changed` (`20261120167500_correction_qualifications_row_changed.sql`) publishes `{table: "correction_qualifications", id: "memory.turn_verdicts:<id>", session_id: null, op}` on `proxy.row_changed` for each inserted live, projected verdict whose `reaction` is `corrected` (a few an hour); the semantic worker's correction tagger waits for it.

Every judgement of an operator turn, append-only: code inserts and reads, never updates or deletes; rows go only when their turn or session is deleted (FK cascade). `mode` is `live` (the production judge), `shadow` (a candidate on a sample, never projected) or `eval` (an offline eval run item). `projected = true` marks the live verdict whose insert also wrote `operator_turns.outcome_id`, in the same statement. A row has one of two shapes: `reaction` and `delivery` (two-axis rubrics) or `legacy_label` (the r3 rubric). `rubric_version` is the effective version: the rubric id, or `<id>+<sha12>` when the prompt in force differs from the built-in text. `input_text` is the exact user message sent, whole; `generation_id`, the token counts and `latency_ms` come from the text call that wrote the words (absent when Jev settled the verdict alone). `cost_usd` is the sum of the prices the verdict's calls reported: Jev's decision call and a text call whose provider prices it. A claude CLI call runs on the Claude subscription and reports no price, so a verdict written by the CLI alone has `cost_usd` NULL and its size only in the token counts. `bundle_id` may be NULL only on live rows. `failure_tags` and `severity` are NULL unless the rubric asks for them. Indexes: `(operator_turn_id, mode, bundle_id)`, `(session_id, created_at DESC)`, `(bundle_id, mode, created_at)`; `generation_id` is deliberately not indexed.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `operator_turn_id` | bigint NOT NULL REFERENCES memory.operator_turns(id) ON DELETE CASCADE |
| `session_id` | bigint NOT NULL REFERENCES sessions.sessions(id) ON DELETE CASCADE |
| `mode` | text NOT NULL CHECK (mode IN ('live', 'shadow', 'eval')) |
| `bundle_id` | bigint REFERENCES eval.bundles(id) |
| `rubric_version` | text NOT NULL |
| `input_builder_version` | text NOT NULL |
| `slices` | text[] NOT NULL DEFAULT '{}' |
| `model` | text NOT NULL |
| `source` | text NOT NULL DEFAULT 'llm' CHECK (source IN ('llm', 'deterministic')) |
| `reaction` | text CHECK (reaction IN ('corrected', 'redirected', 'accepted', 'no_response', 'unclear')) |
| `delivery` | text CHECK (delivery IN ('shipped', 'delivered', 'partial', 'none', 'question', 'not_applicable')) |
| `legacy_label` | text CHECK (legacy_label IN ('accepted', 'shipped', 'corrected', 'abandoned', 'unknown')) |
| `confidence` | real NOT NULL CHECK (confidence >= 0 AND confidence <= 1) |
| `rationale` | text NOT NULL |
| `unmet_ask` | text NOT NULL |
| `evidence_quality` | text NOT NULL CHECK (evidence_quality IN ('verified', 'asserted', 'absent')) |
| `projected` | boolean NOT NULL DEFAULT false |
| `next_genuine_request_id` | bigint |
| `as_of` | timestamptz NOT NULL |
| `input_text` | text NOT NULL; the exact message the judge was given. For a verdict in `memory.left_out_verdicts_v` it is kept and handed to nobody |
| `facts` | jsonb NULL; what the judge took for true, apart from what was only said: `delivery`, and for `shipment` and `check` each `happened` (proven by the turn's own calls, null when they cannot tell), `likely` (a model's estimate, never a proof) and `claimed`. NULL on older rows (`20270101013130`, #719) |
| `attempts` | uuid[] NOT NULL DEFAULT `{}`; the decisions (`decisions.attempts.id`) the verdict was made from. Empty on older rows |
| `generation_id` | text |
| `cost_usd` | double precision |
| `failure_tags` | text[] |
| `severity` | text CONSTRAINT turn_verdicts_severity_check CHECK (severity IN ('none', 'minor', 'major', 'severe')) |
| `prompt_tokens` | integer |
| `completion_tokens` | integer |
| `latency_ms` | integer |
| `corrected_by` | text NULL, `20261231230600`: the model that decided whether the turn was corrected. It can differ from `model`, which gave the rest. NULL without a next message, on `legacy_label` rows and on older rows |
| `created_at` | timestamptz NOT NULL DEFAULT now() |

### `memory.turn_closings(bigint[])` and `memory.turn_answers(bigint[])`

How a turn ended (`20270101011210_turn_final_answers.sql`, #719). `turn_closings` gives one row per turn: `request_id` is its last main request, `stop_reason` why that one stopped, and `answer` what it said, when the session stopped there (`end_turn`, `stop_sequence`, `max_tokens`, `refusal`). A main request is the conversation's own: no side request, no request of an agent, no session recap. Without a final answer `answer` is NULL and `missing` says why: `no_request`, `cut_off`, `still_working` (it went on with a tool, for example when the next message came while it worked) or `said_nothing`. `last_words` is then what the session last said. It is never the final answer.

`turn_answers` gives `(turn_id, answer)` from it. Nothing stands in for a missing answer. For everything said in a turn read `operator_turns.final_assistant_text`.

### `memory.turn_facts`

Added in migration `20260924150000_turn_facts.sql`. One row per closed `memory.operator_turns` row (operator turns
and machine segments), built from captured data by `crates/mike-features/src/dossier/build` with no LLM call. A row is a
cache of facts as of `built_at`; the `*_at_close` columns are as of the turn's `closed_at` and are written once,
on insert.

| Column | Type | Notes |
|---|---|---|
| `operator_turn_id` | `BIGINT PK` | FK → `memory.operator_turns(id)` ON DELETE CASCADE |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `builder_version` | `TEXT NOT NULL` | `turn-facts-v1`; a bump makes every row stale |
| `built_at` | `TIMESTAMPTZ NOT NULL` | the moment the hindsight columns are as of |
| `max_request_id` | `BIGINT NOT NULL` | highest `requests.id` attached to the turn at build; a later attached request makes the text facts stale |
| `prompt_kind` | `TEXT NOT NULL` | effective kind of the opening message as of `built_at`, in J2 codes: `genuine`, `launcher` (a launching program's prompt), `empty`, `peer-message`, `loop-wakeup`, `channel-wake`, `task-notification`, `background-event`, `tool-loaded`, `hook-feedback`, `compaction`, `analysis-probe`, `session-recap` |
| `prompt_rule` | `TEXT` | `a`, `b`, `ab`, `c`, `envelope` or `session`; NULL when no rule fired |
| `prompt_kind_at_close` | `TEXT NOT NULL` | the kind as of `closed_at`, written once |
| `prompt_rule_at_close` | `TEXT` | the rule as of `closed_at`, written once |
| `next_state` | `TEXT NOT NULL` | `resolved`, `pending` or `none_session_settled`; CHECK ties `resolved` to a non-NULL `next_genuine_request_id` |
| `next_genuine_request_id` | `BIGINT` | the next message by the same kind of author: the operator's next genuine message, or for a `launcher` row the program's next prompt; no foreign key, so a facts write never fails on a pruned row |
| `next_genuine_turn_id` | `BIGINT` | its turn, NULL when it opened no row |
| `next_genuine_at` | `TIMESTAMPTZ` | its `requests.created_at` |
| `next_state_at_close` | `TEXT NOT NULL` | `next_state` as of `closed_at`, written once |
| `next_genuine_request_id_at_close` | `BIGINT` | the next genuine message as of `closed_at`, written once |
| `skipped_before_next` | `JSONB NOT NULL` | counts by J2 code of the messages between this one and the next genuine one |
| `reply_window_segment_ids` | `BIGINT[] NOT NULL` | machine segments between this row and the next genuine message |
| `reclassified_at` | `TIMESTAMPTZ` | last build at which the kind, the rule or a non-NULL next genuine message changed; `pending` becoming `resolved` is resolution, not reclassification |
| `text_chars` | `INTEGER NOT NULL` | `char_length(final_assistant_text)` at build, in characters |
| `text_cut_at` | `INTEGER NOT NULL` | character offset just after the last text block from a non-sidecar request; `text_cut_at < text_chars` exactly when the turn ends in sidecar text |
| `last_text_origin` | `TEXT` | origin of the last text block's request |
| `text_spans` | `JSONB NOT NULL` | runs of consecutive text blocks from one origin, in string order: `origin`, `start`, `end`, `first_request_id`, `last_request_id`, offsets in characters into `final_assistant_text`; no assistant text is copied |
| `stop_request_id` | `BIGINT` | the request that gave the turn's final answer, as `memory.turn_closings` names it; NULL when the turn has none. Rows built before `20270101011210` hold the last request with text, which can be a session recap or one that went on with a tool |
| `stop_reason` | `TEXT` | its stop reason (`end_turn`, `max_tokens`, `stop_sequence`, `tool_use`, `pause_turn`, `error`, `refusal`), or `aborted` when it has no response |
| `aborted` | `BOOLEAN NOT NULL` | `stop_reason = 'aborted'` or `close_cause = 'abort'` |
| `interrupted` | `BOOLEAN NOT NULL` | a primary request in the turn carried `[Request interrupted by user` |
| `close_cause` | `TEXT NOT NULL` | `next_prompt`, `idle_reap` or `abort` |
| `checks_run` | `JSONB NOT NULL` | one element per Bash check (test, lint, typecheck, build, perf, migrate, gate) with the full command, exit code and rejected, background and pending flags |
| `checks_count` | `INTEGER NOT NULL` | number of elements of `checks_run` |
| `checks_failed` | `INTEGER NOT NULL` | elements with a positive exit code |
| `ended_on` | `TEXT NOT NULL` | how the non-sidecar text ends: `report`, `question`, `handback`, `promise_or_wait`, `other` or `none`; an input for judges and steerers, never a trigger |
| `ended_on_version` | `TEXT NOT NULL` | `ended-on-v1` |
| `finish_check` | `TEXT` | the session's answer when it was held before it stopped and shown what it had been asked: `nothing` (nothing was missing) or `found` (its final text says what was). NULL for any other turn and for a check that got no answer. Added in `20261231213000_turn_facts_finish_check.sql`; written after the row by `finish_checks::record`, so an upsert of the other facts never clears it. A build fills the turns closed in the last two days, `mike dossier-backfill --stage facts` those since its `--from`, without a `builder_version` bump |

The table holds no session class: the session's kind decides it through `sessions.session_class_of(kind)`.

**Indexes:** the primary key; `idx_turn_facts_session` on `(session_id, operator_turn_id)`;
`idx_turn_facts_pending` on `(session_id)` WHERE `next_state = 'pending'`; `idx_turn_facts_built_at` on
`(built_at) INCLUDE (session_id)` (`20261120120001`), the sessions whose turn facts the seat-memory refresh
has not seen yet; `idx_turn_facts_finish_found` on `(operator_turn_id)` WHERE `finish_check = 'found'`
(`20261231213002`), what the Improvement page lists; `idx_turn_facts_finish_check` on `(operator_turn_id)`
INCLUDE `(finish_check)` WHERE `finish_check IS NOT NULL` (`20261231213003`), what it counts.

The migration also extends `feature_toggles_key_check` with `dossier_builder` (default off, switched on after deploy; local derivation only)
and inserts its `config.feature_toggles` row with `operator_set = false`.

**Steering facts** (migration `20260925000200_turn_facts_steering_facts.sql`) add these columns, written by
`dossier::steering_facts` as of the turn's `closed_at`:

| Column | Type | Meaning |
|---|---|---|
| `wait_backing` | `TEXT` | the strongest backing for a wait at close: `work_item`, `scheduled_wake`, `monitor`, `peer_reply`, `operator_requested`, `unknown` (a Monitor, ScheduleWakeup or CronCreate launch the registry does not parse yet) or `none`; NULL until computed |
| `wait_backing_refs` | `JSONB NOT NULL DEFAULT '[]'` | every backing found, whole, as evidence |
| `observed_after_change` | `BOOLEAN` | NULL when the turn changed nothing; true when a check, run, request, browser read or render with a result followed the last change |
| `last_change_use_id`, `last_change_at` | `BIGINT`, `TIMESTAMPTZ` | the last mutating `tools.uses` row (no foreign key, so retention can delete tool rows) |
| `last_observation_use_id`, `last_observation_at` | `BIGINT`, `TIMESTAMPTZ` | the last observing call after that change |
| `observation_kind` | `TEXT` | `test`, `build`, `lint`, `gate`, `run`, `http`, `browser`, `render`, `deploy_poll` or `read_back` (the session read back what it had just written) |
| `steering_facts_version` | `SMALLINT NOT NULL DEFAULT 0` | 0 until computed; `mike dossier-backfill --stage steering-facts` recomputes rows below the current version |

Every source is bounded by the as-of moment, and none reads a verdict or a label, so a replay at T sees only what existed at T.
The session class is `sessions.session_class_of(kind)` of the session's kind on `sessions.sessions`, and its rule is the kind's `kind_rule`. The class and its rule are returned by the REST view
`GET /api/sessions/{id}/turns/{turn_id}/steering-facts?as_of=`, which shows the computed facts next to the persisted row.

---

### `memory.turn_facts_backstop_attempts`

Added in `20261102230000_turn_facts_backstop_attempts.sql`. The dossier backstop used to re-serve every
turn whose captured sources were not yet consistent on each 60 s tick, forever, and such sessions sorted
first and filled the batch. Each time the backstop serves a stale turn, the candidates query
(`store/persistence/turn_facts/candidates.sql`) now records an attempt here and skips the turn until
`retry_after` (60 s, doubling per attempt, capped at 1 h), and for good once `unbuildable_at` is set, which
happens when the attempt count reaches the query's cap parameter. Writing the turn's facts deletes its
row (`turn_facts/upsert.sql`, `turn_facts/write.rs`).

| Column | Type | Purpose |
|---|---|---|
| `operator_turn_id` | `BIGINT PRIMARY KEY` | FK → `memory.operator_turns(id)` ON DELETE CASCADE |
| `attempt_count` | `INTEGER NOT NULL` | CHECK `> 0` |
| `last_attempt_at` | `TIMESTAMPTZ NOT NULL` | |
| `retry_after` | `TIMESTAMPTZ NOT NULL` | The turn is left alone until this time |
| `unbuildable_at` | `TIMESTAMPTZ NULL` | Set once the attempt cap is reached; the turn is then skipped permanently |

---


### `memory.ask_ledger_entries` (widened by `20260924180000_ask_ledger_dossier_entries.sql`)

The ask ledger gains the request that carried each ask and who set its kind. `kind` also accepts
`redirect`, which only the judge writes.

| Column | Type | Purpose |
|---|---|---|
| `request_id` | `BIGINT NULL` | `requests.requests.id` of the prompt; no FK; unique when present (`uq_ask_ledger_entries_request`) |
| `kind_source` | `TEXT NOT NULL DEFAULT 'keyword'` | `keyword`, `judge` or `operator` |
| `keyword_kind` | `TEXT NULL` | the keyword classifier's kind at insert, never changed; NULL before JC03 |
| `judged_kind`, `judged_at` | `TEXT NULL`, `TIMESTAMPTZ NULL` | what the correction classifier wrote and when, whatever the kind is now; NULL when someone else had decided first (`20270101013140`, #719) |
| `kind_updated_at` | `TIMESTAMPTZ NULL` | when a judge or operator last changed `kind` |

`operator_turn_id` is now filled by the dossier builder, which links each row to the turn its
`request_id` opened. The steerer path appends with `request_id`; the builder path adds a row for an
operator turn the steerer missed. The inspection route returns every row with a
`genuine` flag: true when the row's request is classified `operator` or has no classification
(`fetch_ask_ledger_inspection`).

### `memory.acceptance_criteria_maps`

History: nothing reads or writes this table. Added in `20260820000002_acceptance_criteria_maps.sql`
(GitHub issue temet-ai/mike-private#152). Each row is one version of a session's acceptance criteria, authored
from the operator's accumulated words only; a later ask added a new `version` and overwrote nothing.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `version` | `INTEGER NOT NULL` | 1 for the first authoring, incrementing per re-author |
| `ask_entry_count` | `INTEGER NOT NULL` | How many ask-ledger entries the writer was shown |
| `model` | `TEXT NULL` | The model that authored it |
| `output_tokens` | `INTEGER NULL` | Output tokens billed; NULL when the provider reported no usage |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `last_ask_entry_id` | `BIGINT NULL` | Added by `20261007100000_acceptance_criteria_last_ask_entry.sql` and backfilled from `memory.ask_ledger_entries`; the newest entry the authoring saw. No FK |

**Constraints:**
- `acceptance_criteria_maps_version_positive`: `version >= 1`
- `acceptance_criteria_maps_session_version_uniq`: UNIQUE `(session_id, version)`

---

### `memory.acceptance_criteria`

History: nothing reads or writes this table. Added in `20260820000002_acceptance_criteria_maps.sql` (issue
temet-ai/mike-private#152). One criterion within a map, as a row rather than a jsonb entry because each carries its
own provenance. `operator` restates something the operator said, with the words in `operator_span`;
`inferred` came from repo context.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `map_id` | `BIGINT NOT NULL` | FK → `memory.acceptance_criteria_maps(id)` ON DELETE CASCADE |
| `ord` | `INTEGER NOT NULL` | Position within the map |
| `criterion` | `TEXT NOT NULL` | |
| `provenance` | `TEXT NOT NULL` | `operator` or `inferred` |
| `operator_span` | `TEXT NULL` | The operator's own words the criterion rests on; required for `operator`, forbidden for `inferred` |

**Constraints:**
- `acceptance_criteria_provenance_check`: `provenance IN ('operator', 'inferred')`
- `acceptance_criteria_operator_span_backs_the_claim`: `(provenance = 'operator' AND operator_span IS NOT NULL AND length(trim(operator_span)) > 0) OR (provenance = 'inferred' AND operator_span IS NULL)`
- `acceptance_criteria_non_empty`: `length(trim(criterion)) > 0`
- `acceptance_criteria_map_ord_uniq`: UNIQUE `(map_id, ord)`

**Indexes:**
- `idx_acceptance_criteria_map_ord`: `(map_id, ord)` (BTree)

---



### `memory.dossier_entries`

Added in migration `20260924180000_ask_ledger_dossier_entries.sql`. Directives (`kind = 'directive'`:
`data.class`, `data.polarity`, `data.pattern`, `data.span`) extracted from genuine operator prompts,
and promises (`kind = 'promise'`: `data.span`, `data.backing`, `data.registry_coverage`,
`data.session_class`) opened for turns whose `turn_facts.ended_on = 'promise_or_wait'`. Promises are
phrase-selected and are not a complete record of waits.

`data.decided_by` on a directive says who settled it: `jev` (the decision model) or `word_rule` (the model
answered under its threshold, so the word rule stands). A directive without it was written by the word rule
and no answer has come yet; the dossier builder asks again. An answer that contradicts such a row gives it
status `withdrawn`, with `closed_at` at its own `effective_at` and `closed_by` at its own `source_ref`, so it
was never in force, and moves its `polarity` to `read_as`. A reading the model rejects before any row exists is
stored the same way. A directive that a withdrawn row had superseded becomes `open` again, and so does a
withdrawn prohibition when a later answer says the operator forbids it. `data.span` moves to the sentence that
gave the directive when its prompt is settled (#1050).

`trg_dossier_directives_row_changed` (`20261120167200_dossier_directives_row_changed.sql`) publishes `{table: "dossier_directives", id, session_id, op}` on `proxy.row_changed` for each inserted row with `kind = 'directive'`. The semantic worker waits for it before it asks again for directives without a semantic item; directives are written a few times a day, so the commit-time NOTIFY lock is negligible.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `operator_turn_id` | `BIGINT NULL` | FK → `memory.operator_turns(id)` ON DELETE SET NULL |
| `kind` | `TEXT NOT NULL` | `directive` or `promise` |
| `data` | `JSONB NOT NULL` | per kind, above |
| `status` | `TEXT NOT NULL DEFAULT 'open'` | `open`, `kept`, `broken`, `withdrawn`, `superseded`. A promise changes at most once; a directive moves between `open`, `superseded` and `withdrawn`, as above |
| `source` | `TEXT NOT NULL` | `capture`, `judge` or `operator` |
| `source_ref` | `TEXT NOT NULL` | provenance as `<schema.table>:<id>` |
| `dedup_key` | `TEXT NOT NULL` | `request:<id>:<class>:<polarity>` or `turn:<id>`; unique with `kind` |
| `extractor_version` | `TEXT NOT NULL` | `directives-v1`, `promises-v1` |
| `effective_at` | `TIMESTAMPTZ NOT NULL` | when it happened |
| `recorded_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | when mike learned it |
| `closed_at`, `close_recorded_at` | `TIMESTAMPTZ NULL` | when it ended, when mike learned that |
| `closed_by` | `TEXT NULL` | what ended it, same pattern as `source_ref` |

As of T an entry is visible when `recorded_at <= T` and open unless `close_recorded_at <= T`
(`list_entries_as_of`). Rows are never deleted. **Indexes:** `(session_id, effective_at)`; partial
`(session_id) WHERE status = 'open'`; unique `(kind, dedup_key)`.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `closed_at` | timestamptz |
| `close_recorded_at` | timestamptz |

### `memory.directive_proposal_evidence`

| Column | Definition |
|---|---|
| `proposal_id` | bigint NOT NULL REFERENCES memory.directive_proposals(id) ON DELETE CASCADE |
| `kind` | text NOT NULL CHECK (kind IN ('dossier_entry', 'turn_verdict', 'evaluation', 'session_end')) |
| `ref_id` | bigint NOT NULL |
| `operator_turn_id` | bigint REFERENCES memory.operator_turns(id) ON DELETE SET NULL |
| `session_id` | bigint REFERENCES sessions.sessions(id) ON DELETE SET NULL |
| `observed_at` | timestamptz NOT NULL |
| `detail` | jsonb NOT NULL DEFAULT '{}'::jsonb |

### `memory.directive_lessons`

Added in migration `20260929000001_improvement_schema.sql` (JC21, "judgement at work"). One row
per `(directive proposal, lesson)` the JC18 J6 approval wrote — one target project can mean one
proposal produces several lessons, one row each. `project_id` is denormalized from the lesson for
a direct per-project listing without a join back through `memory.lessons`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `proposal_id` | `BIGINT NOT NULL` | FK → `memory.directive_proposals(id)` ON DELETE CASCADE |
| `lesson_id` | `BIGINT NOT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` ON DELETE SET NULL; a proposal's decision history outlives its project, matching `directive_proposals.project_id`'s own rule |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Constraints:** `uq_directive_lessons_proposal_lesson` UNIQUE `(proposal_id, lesson_id)`.
**Indexes:** `idx_directive_lessons_proposal` on `proposal_id`; `idx_directive_lessons_lesson` on
`lesson_id`; `idx_directive_lessons_project` on `project_id WHERE NOT NULL`.

### `memory.skill_drafts`

Added in migration `20261014120000_skill_drafts.sql` (mike#613). One row per `SKILL.md` the skill
author pass (`crates/mike-lessons/src/lesson_proposer/skill_author.rs`) drafted from one topic's accepted
lessons, following the skill-creator method, with the trigger queries its evaluation needs.
Migration `20261015120000_skill_drafts_drop_unused_eval_columns.sql` dropped the `test_prompts` and
`assertions` columns the table was created with, because no evaluation step graded them. The pass runs after the topic pass on the lesson proposer's tick, behind the
`judge_lessons` toggle, and drafts the topic with the most lessons that has no draft at its current
lesson watermark (the highest lesson id in the topic). The promoter
(`mike learning promote`, `crates/mike-lessons/src/lesson_promotion/`) ships a draft as the folder's `SKILL.md`, with
its reference files under `references/`, only once its status is `accepted` and its watermark is still
current; otherwise it writes the generated lesson list as before.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `folder` | `TEXT NOT NULL` | Skill folder: the topic, or `<topic>-<agent>` when every lesson in the topic belongs to that one agent |
| `agent_id` | `BIGINT NULL` | FK → `agents.agents(id)` ON DELETE SET NULL |
| `topic` | `TEXT NULL` | The lesson topic the draft was written for; used to find an existing skill with the same purpose (`crates/mike-lessons/src/lesson_proposer/purpose.rs`) |
| `lesson_watermark` | `BIGINT NOT NULL` | Highest lesson id in the topic when drafted |
| `lesson_ids` | `BIGINT[] NOT NULL` | The lessons the draft was written from |
| `model` | `TEXT NOT NULL` | Author model id |
| `description` | `TEXT NOT NULL` | The skill's trigger description |
| `skill_md` | `TEXT NOT NULL` | The whole `SKILL.md`, frontmatter included: a short orientation that points to every reference file with when to read it |
| `reference_files` | `JSONB NOT NULL DEFAULT '[]'` | `[{name, when_to_read, content}]`, each written to `references/<name>.md`; the detailed instructions, read only when `SKILL.md` sends the reader there |
| `trigger_queries` | `JSONB NOT NULL DEFAULT '[]'` | `[{query, should_trigger}]` for the description trigger eval |
| `status` | `TEXT NOT NULL DEFAULT 'draft'` | `draft` (written, not started), `evaluating` (the eval loop holds it and may have partial work in `eval_progress`), `accepted` or `rejected` |
| `eval` | `JSONB NULL` | The evaluation's result once decided: `evaluator_version` (which version of the evaluation method produced it), `models`, the `siblings` (other drafts of the project) and `real_skills` (`request_ids` of the captured requests whose skill list was read, `seen` skills across them, and the `skills` sampled from them) it was compared with, `trigger` (score and every query's answer), `review` (the reviewer's `decision`: `approve`, `patch`, `nothing_to_save`, `wrong_place` or `unusable` for a patch that failed the shape checks; its `reason`; the `overlap` it named, the existing skill, rule, agent or memory file that already covers the content or should own it; `belongs_in`: `rule`, `existing_skill`, `agent_persona`, `memory_file` or `nowhere`; and for a patch the `patched_description`, `patched_skill_md` and the `original_*` texts), `recheck` (the trigger test run again on a patched draft, else null), `calls` (model calls spent), `verdict` (accepted, threshold, reasons) and `findings` (missed trigger queries and wrongly triggered queries of the test that decided). A draft the loop could not evaluate holds `{evaluator_version, error, attempts}` instead |
| `eval_progress` | `JSONB NULL` | The checks done so far while `evaluating`; cleared when `eval` is stored |
| `revision` | `INTEGER NOT NULL DEFAULT 1` | Which draft this is at the topic and lesson watermark, 1 to 3. A rejected draft is redrafted with its evaluation as author input, up to three drafts per watermark |
| `generation_id` | `TEXT NULL` | |
| `cost_usd` | `DOUBLE PRECISION NULL` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `evaluated_at` | `TIMESTAMPTZ NULL` | When `eval` was stored |

**Constraints:** UNIQUE `(project_id, folder, lesson_watermark, revision)`; CHECK `revision BETWEEN 1 AND 3`.
**Indexes:** `skill_drafts_status_idx` on `(status, created_at)`.

The eval loop (`crates/mike-lessons/src/lesson_proposer/skill_eval.rs`, migration
`20261014160000_skill_draft_eval.sql`) runs after the author pass on the same tick and call
budget, one draft per tick, `evaluating` drafts first. It is a gate of three to five model calls.
The trigger test asks the model, in batches of ten messages (twenty trigger queries are two calls,
each batch holding half of the queries that should trigger and half that should not), which skills
it would load, given the skill's name and description among the skills the project's sessions
listed and up to five other drafts of the project. The listed skills are read from the skill list
(`The following skills are available for use with the Skill tool:`) in the system prompt or
messages of the project's newest captured requests, one request per session for up to five
sessions among the newest 24 requests of 20,000 to 600,000 bytes, and sampled to 60 skills when
more are seen; `real_skills.listed` keeps all of them. One reviewer call then sees, as data in
marked blocks it must not obey, the draft `SKILL.md`, its reference files, the lessons it was
written from, every skill that already exists in the project (name and description), the agent
the lessons are scoped to and the trigger result. It answers `approve`; `patch` with a corrected
`SKILL.md`; `nothing_to_save` (already covered, naming the existing item); or `wrong_place`
(the content belongs in a rule, an existing skill, an agent persona, a memory file or nowhere,
naming the item). A draft that overlaps an existing skill by purpose is `wrong_place` with
`existing_skill`. A patched draft is checked on the trigger test once more with its new
description. A draft is accepted when the reviewer approves and its trigger score is at least
0.80, or the reviewer patches and the patched draft's trigger score is at least 0.80; an accepted
patch replaces `description` and `skill_md`, and the original text stays in `eval.review`.
Otherwise it is rejected. A draft the reviewer answers `nothing_to_save` or `wrong_place` is not
redrafted at that lesson watermark. A draft needing more calls than one tick's budget allows is
finished over several ticks. Whether a shipped skill helped is measured afterwards from live use,
in `memory.skill_live_outcomes`.

`EVALUATOR_VERSION` in `skill_eval.rs` names the evaluation method and is written into `eval` as
`evaluator_version` and into `eval_progress`. At the start of every eval pass, rejected drafts
whose `eval` carries a lower `evaluator_version` (or none) are set back to `draft` with `eval`,
`evaluated_at`, `eval_progress` and their `skill_draft_eval_failures` row cleared, so the first
pass after a deploy that raises the version evaluates them again. Saved `eval_progress` from
another version is discarded and the draft starts over.

### `memory.skill_live_outcomes`

Added in migration `20261014240000_skill_live_outcomes.sql` (mike#613). How a skill the learning
promoter shipped has done in real use: one row per project, skill folder and shipment. The
promoter (`crates/mike-lessons/src/lesson_promotion/`) measures each skill it owns in its
ledger (`~/.local/state/mike-learning-promotion/skill-installs.json`, matched by project uuid and
folder, not by name alone) on every run and stores the numbers
itself; `POST /api/learning/skill-outcomes` stores the same rows and has no caller now. A load is a `Skill` tool use of the folder in the project
since `window_start` (the shipment day, at most 30 days back). A loaded turn is a genuine operator
turn with a request that carried a load; it is judged when its `memory.operator_turns.reaction` is
`accepted`, `corrected` or `redirected`. The base counts are the same over all of the project's
genuine, judged operator turns in the window.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `folder` | `TEXT NOT NULL` | The skill folder |
| `first_shipped_on` | `DATE NOT NULL` | The ledger's `first_emitted`; a skill shipped again after a retirement is a new row |
| `window_start`, `window_end` | `TIMESTAMPTZ NOT NULL` | The measured window |
| `loads`, `load_sessions`, `loaded_turns` | `INTEGER NOT NULL` | Skill uses, the sessions they came from, the operator turns that contained one |
| `judged_turns`, `corrected_turns` | `INTEGER NOT NULL` | Of the loaded turns, those judged and those judged corrected |
| `base_judged_turns`, `base_corrected_turns` | `INTEGER NOT NULL` | The same two counts over all of the project's turns in the window |
| `retired_at`, `retired_reason` | `TIMESTAMPTZ`, `TEXT` | Set together, never cleared by a later measurement. `unloaded`: no load for 30 days. `corrected_above_base`: a corrected rate (`corrected_turns / judged_turns`) above the base rate by more than chance explains, with at least 10 judged turns on both sides |
| `measured_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:** primary key `(project_id, folder, first_shipped_on)`; CHECKs keep the counts
non-negative and ordered (`judged_turns <= loaded_turns`, `corrected_turns <= judged_turns`,
`base_corrected_turns <= base_judged_turns`).

A retired skill's row is part of the next skill draft's author input: while no draft that is not
rejected has been written for the folder since `retired_at`, `RETIRED SKILL` in the author input
carries these numbers and the last accepted draft's text, so the topic is rewritten instead of
repeated.

`memory.skill_evidence_v` is the per-skill read for the learning observer: one row per project and
folder with the newest draft's status and evaluation (`trigger_score`, `patched_trigger_score`,
`review_decision`, `review_reason`, `review_overlap`, `review_belongs_in`, `eval_calls`,
`eval_error`) beside the newest shipment's live numbers (`loads`, `corrected_rate`,
`base_corrected_rate`, `retired_reason`). The weekly learning audit reports the live half in
`## Live use of shipped skills`.

### `memory.skill_draft_failures`

Added in the same migration. One row per topic and lesson watermark at which the skill author
pass failed: the model call failed, the draft was rejected by its shape check, or it could not be
written. The pass waits 2^`attempts` hours after each failure and stops trying the topic after
three, until a new lesson raises its watermark, so a topic that cannot be drafted is not retried
on every tick.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `folder` | `TEXT NOT NULL` | As in `memory.skill_drafts` |
| `lesson_watermark` | `BIGINT NOT NULL` | The watermark the attempts were made at |
| `attempts` | `INTEGER NOT NULL DEFAULT 1` | Failed attempts at this watermark |
| `last_error` | `TEXT NOT NULL` | The last failure's reason |
| `last_failed_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Primary key:** `(project_id, folder, lesson_watermark)`.

### `memory.harvest_runs`

Added in migration `20261014140000_harvest_runs.sql` (mike#611). One row per finished model reply in
which the memory harvester (`crates/mike-lessons/src/memory_harvester/`) found at least one
`<mem:update>` tag; a reply with no tag writes no row. The weekly learning audit sums these rows
to show whether sessions use the memory verb grammar. `request_id` has no foreign key because the
retention sweep deletes old requests and this record is meant to outlive them.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL |
| `request_id` | `BIGINT NOT NULL` | The request whose reply carried the tags |
| `tags_found` | `INTEGER NOT NULL` | Tags the parser recognised |
| `lessons_written` | `INTEGER NOT NULL` | Tags stored as new lessons |
| `lessons_skipped` | `INTEGER NOT NULL` | Tags not stored: a lesson with the same text already exists, or the write failed |
| `lessons_truncated` | `INTEGER NOT NULL` | Stored bodies cut to `max_lesson_bytes` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:** `harvest_runs_created_at_idx` on `created_at`.

### `memory.skill_draft_eval_failures`

Added in migration `20261014160000_skill_draft_eval.sql`. One row per skill draft whose evaluation
failed: a model call failed or the grader returned an unusable answer. The eval loop waits
2^`attempts` hours after each failure and rejects the draft, with the last error in its `eval`,
after the third. A model refusal from the call limiter is not a failure.

| Column | Type | Purpose |
|---|---|---|
| `draft_id` | `BIGINT PRIMARY KEY` | FK → `memory.skill_drafts(id)` ON DELETE CASCADE |
| `attempts` | `INTEGER NOT NULL DEFAULT 1` | Failed attempts |
| `last_error` | `TEXT NOT NULL` | The last failure's reason |
| `last_failed_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

### `memory.skill_policies`

Added in `20261014210000_skill_review_controls.sql`, for the Skills page (`/skills`, routes under
`/api/skills` in `crates/mike-lessons/src/api/skills/`). Whether mike may write learned skills into a project's
checkouts on its own: `auto` (the promoter, `mike learning promote`, ships drafts that passed
evaluation, or a generated skill when there is none) or `ask` (it ships only drafts the user approved). A
project with no row is `ask`, so a project first seen after this table was created never receives a skill
unasked; the migration writes `auto` for every unmerged project that existed when it ran. Read and written
by `store/persistence/lessons/skill_review.rs` and `skill_review_writes.rs`.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT PRIMARY KEY` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `mode` | `TEXT NOT NULL` | CHECK `IN ('auto', 'ask')` |
| `changed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `changed_by` | `TEXT NOT NULL` | |

---

### `memory.skill_retirements`

Added in `20261014210000_skill_review_controls.sql`. Skill folders the user retired on the Skills page. The
promoter removes them from every checkout and does not write them again until the user restores the
folder, which deletes the row. Read and written by `store/persistence/lessons/skill_review.rs` and
`skill_review_writes.rs`.

| Column | Type | Purpose |
|---|---|---|
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `folder` | `TEXT NOT NULL` | The skill folder name |
| `retired_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Primary key:** `(project_id, folder)`.

---

### `memory.skill_installs`

Added in `20261014210000_skill_review_controls.sql`. What the learning promoter last wrote into project
checkouts on each machine, written by the promoter at the end of every run
(`store/persistence/lessons/skill_review_writes.rs`; each report replaces that machine's rows): the `SKILL.md` path, the draft it came from (NULL for the generated skill), when it was
first written and, once removed, when and why. `lessons/skill_coverage.sql` uses the live rows to decide
which `skill`-placed lessons a shipped skill already covers (lessons at or below the install's
`lesson_watermark` whose topic slug matches the folder). Read by the Skills page (`skill_review.rs`).

| Column | Type | Purpose |
|---|---|---|
| `machine_uuid` | `UUID NOT NULL` | No FK to `projects.machines`. The machine's name is read from `projects.machines` by this uuid; the text copy `machine_name` and its fill trigger were dropped by `20261222100000_skill_installs_drop_machine_name.sql` (#671) |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `folder` | `TEXT NOT NULL` | The skill folder name |
| `skill_path` | `TEXT NOT NULL` | The `SKILL.md` path on that machine |
| `draft_id` | `BIGINT NULL` | FK → `memory.skill_drafts(id)` ON DELETE SET NULL; NULL for the generated skill |
| `lesson_watermark` | `BIGINT NOT NULL` | The highest lesson id the shipped skill was built from |
| `first_written` | `DATE NOT NULL` | |
| `retired_at` | `DATE NULL` | When the promoter removed it |
| `retired_reason` | `TEXT NULL` | CHECK `IN ('unloaded', 'corrected_above_base', 'user', 'policy')` (`corrected_above_base` added by `20261015090000_skill_install_corrected_reason.sql`): `unloaded` no load in 30 days; `corrected_above_base` at least 10 loads and the turns that loaded it were corrected more often than the project's turns over the same window; `user` retired on the Skills page; `policy` the project asks first and the user has not approved it |
| `reported_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Primary key:** `(machine_uuid, project_id, folder)`.

**Indexes:**
- `skill_installs_project_idx`: `(project_id, folder)` (BTree)

---




### The user's decisions on rule and agent proposals

Added in migration `20261016100000_lesson_placement_reviews.sql`, for the Proposals page
(`/proposals`, routes under `/api/proposals` in `crates/mike-lessons/src/api/proposals.rs`).

`memory.lesson_placement_reviews`: one row per lesson placed as `rule` or `agent` that the user has
decided, keyed `lesson_id` (cascades with the lesson): `decision` (`accepted` or `declined`) and
`decided_at`. A lesson with no row is undecided; undoing a decision deletes the row. Nothing writes
an accepted proposal into a rule or agent file yet; the page shows the file and the text to add.

### The user's control over learned skills

Added in migration `20261014210000_skill_review_controls.sql`, for the Skills page (`/skills`,
routes under `/api/skills` in `crates/mike-lessons/src/api/skills/`). The learning promoter
(`mike learning promote`) reads the first three and writes the fourth itself
(`lesson_promotion/publish.rs`); `POST /api/skills/installs` writes the same rows and has no caller now.

`memory.skill_drafts` gains four columns: `review` (`approved` or `rejected`, the user's decision,
NULL when undecided), `reviewed_at`, `edited_at`, and `authored_skill_md` (the author pass's text,
kept the first time the user edits `skill_md`).

`memory.skill_policies`: one row per project, `mode` `auto` (ship drafts that passed review, or a
generated skill when there is none) or `ask` (ship only drafts the user approved), with
`changed_at` and `changed_by`. A project with no row is `ask`. The migration writes `auto` for
every project that existed when it ran.

`memory.skill_retirements`: `(project_id, folder)` the user retired, with `retired_at`. The
promoter removes the folder from every checkout and does not write it until the row is deleted.

`memory.skill_installs`: what the promoter last wrote on each machine, keyed
`(machine_uuid, project_id, folder)`: `skill_path`, `draft_id` (NULL for the
generated skill), `lesson_watermark`, `first_written`, and once removed `retired_at` and
`retired_reason` (`unloaded`, `corrected_above_base`, `user` or `policy`). Each report replaces
that machine's rows.

The Skills page reads each folder's newest draft (its trigger score, the re-checked score after a
reviewer rewrite, and the reviewer's decision, reason, named overlap and place from `eval.review`)
beside the newest row of `memory.skill_live_outcomes` for that folder, and the project list shows
each project's live skill count against the `lessons.skills.max_per_project` setting.
Index `skill_installs_project_idx` on `(project_id, folder)`.

### `memory.lesson_proposal_evidence`

Added in migration `20260929000001_improvement_schema.sql` (JC21). One row per
`memory.turn_verdicts` row or, since `20261231212502` (#697), `memory.interjections` row or, since
`20261231213005`, find (a check whose answer said what the session had left out) the lesson proposer (`crates/mike-lessons/src/lesson_proposer/`) has examined,
whether or not it produced or reinforced a lesson. `verdict_id` is `UNIQUE` — it is both the
anti-join key the candidate-selection query in `store/persistence/lessons/proposals.rs` uses to
skip an already-examined verdict (`rust-database-reliability.md` allows this: the uniqueness lives on a real
surrogate FK, never on a sha), and the invariant that a verdict is examined at most once.
`lesson_id` is `NULL` when the proposer looked at the verdict and wrote no lesson (confidence
below threshold, no resolved correcting message, or the model's own `rule = null`); set when it
created a new raw lesson or reinforced an existing one (`consolidation_count` on that lesson
incremented in the same statement). `similar_corrections` holds the up-to-three earlier
corrections (`semantic::Retriever::neighbours`, kind `Correction`) the proposer read before
deciding, with their existing lessons if any, exactly as read — genuinely schemaless per-call
context, not a domain object array. Named `similar_corrections`, not `similar`: `SIMILAR` is a
reserved PostgreSQL keyword (the `SIMILAR TO` operator) and cannot be used unquoted as a column
identifier, in `CREATE TABLE` or in an `INSERT` column list.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `lesson_id` | `BIGINT NULL` | FK → `memory.lessons(id)` ON DELETE CASCADE; NULL = examined, no lesson |
| `verdict_id` | `BIGINT NULL UNIQUE` | FK → `memory.turn_verdicts(id)` ON DELETE CASCADE; the anti-join key and one-attempt-per-verdict invariant |
| `interjection_id` | `BIGINT NULL UNIQUE` | FK → `memory.interjections(id)` ON DELETE CASCADE; the same for an interjection |
| `finish_check_turn_id` | `BIGINT NULL UNIQUE` | FK → `memory.operator_turns(id)` ON DELETE CASCADE; the same for a find: the turn of the check. CHECK `lesson_proposal_evidence_source_check`: exactly one source is set. The row's `operator_turn_id` is the turn before the check |
| `worked_turn_id`, `worked_kind` | `BIGINT NULL`, `TEXT NULL`, unique together | Added in `20261231235300`: the turn in which a session proved a method (FK → `memory.operator_turns(id)` ON DELETE CASCADE) and what the learning audit found in it. It is the fourth source that `lesson_proposal_evidence_source_check` allows, and it is no correction. The row's `operator_turn_id` is the same turn. With no `lesson_id`, `reason` is a code such as `covered_by: lesson 12` |
| `worked_request_ids` | `BIGINT[] NULL` | The requests that show the method and its proof, in order; no foreign key, so the record outlives them |
| `worked_independent` | `BOOLEAN NULL` | Whether the session found the method by itself (`proposals/worked_examples/independent.sql`). Two independent sessions make the example `daily` |
| `operator_turn_id` | `BIGINT NOT NULL` | FK → `memory.operator_turns(id)` ON DELETE CASCADE |
| `similar_corrections` | `JSONB NOT NULL DEFAULT '[]'` | Up to three earlier similar corrections read before deciding, with their existing lessons if any |
| `model` | `TEXT NOT NULL` | Proposer model id |
| `cost_usd` | `DOUBLE PRECISION NULL` | |
| `generation_id` | `TEXT NULL` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:** `idx_lesson_proposal_evidence_lesson` on `lesson_id WHERE NOT NULL`;
`idx_lesson_proposal_evidence_turn` on `operator_turn_id`.

**View `memory.lesson_backers_v`** (`lesson_id`, `holder_id`): the lessons whose evidence counts for
a lesson when it is promoted. That is the lesson itself, one it replaced or refined when it was
written, and the other rules rewritten from the same text. A row of evidence is kept once, with one
lesson: when the shape pass rewrites a long lesson into several rules, the first of them holds it.

### `memory.lesson_proposal_jobs`

Added in `20261005000000_learning_proposal_queue.sql`. One durable replay job per verdict or, since
`20261231212501` (#697), per interjection or, since `20261231213004`, per find for the lesson proposer (`crates/mike-lessons/src/lesson_proposer/`, queue code in
`store/persistence/lessons/proposals/queue.rs`): when a proposal has been produced but cannot be written
because embedding is unavailable, the immutable proposer inputs and the wire response are saved here as
`awaiting_embedding` and replayed once `next_attempt_at` is due (back-off `15 * 2^n` s capped at 1 h,
`retry_count` capped at 16), ending `applied`; a job whose nudge question (`prod_detect`) got no answer keeps
that status without a back-off and only moves behind the others through `updated_at` (#1050), also while
the question waits after a refused or unreadable answer; three days of those end the asking; a job whose verdict is no longer in
`memory.lesson_eligible_corrections_v` becomes `rejected`; a job from an interjection or a find has no such check. A find that is not
about the same kind of step as a lesson or another session's find waits as `awaiting_repeat` with its rule's
embedding, and becomes `applied` when a later find of another session, in any project, makes a lesson of both.
A job from a find does not wait for a project. Any other job whose session is on the `(no project)`
sentinel is not replayed and stays `awaiting_embedding` until the session has a project; the replay uses
the project the session is in then, not the one in `candidate` (mike#570). JSONB holds replay DTOs, not filter keys; the
lifecycle and budget fields are typed.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `verdict_id` | `BIGINT NULL UNIQUE` | FK → `memory.turn_verdicts(id)` ON DELETE CASCADE |
| `interjection_id` | `BIGINT NULL UNIQUE` | FK → `memory.interjections(id)` ON DELETE CASCADE |
| `finish_check_turn_id` | `BIGINT NULL UNIQUE` | FK → `memory.operator_turns(id)` ON DELETE CASCADE: the turn of the check. CHECK `lesson_proposal_jobs_source_check`: exactly one source is set |
| `worked_turn_id`, `worked_kind` | `BIGINT NULL`, `TEXT NULL`, unique together | Added in `20261231235300`: the find a worked example was drafted from. `candidate` is then a `WorkedFind` and `proposed` the draft without its quotes, `{}` once it is turned down. Queue code in `proposals/worked_examples.rs` |
| `rule_embedding`, `rule_embedding_model` | `VECTOR(768) NULL`, `TEXT NULL` | What a later find is compared with. CHECK `lesson_proposal_jobs_awaiting_repeat_check`: both are set on an `awaiting_repeat` row, which only a find can be |
| `candidate` | `JSONB NOT NULL` | The `CorrectionCandidate` the proposer was given; its `project_id` is the session's project at that time |
| `proposed` | `JSONB NOT NULL` | The `ProposedLesson` the model returned |
| `similar` | `JSONB NOT NULL` | The similar lessons shown to the model |
| `model` | `TEXT NOT NULL` | |
| `cost_usd` | `DOUBLE PRECISION NULL` | NULL when the provider reported no usage |
| `generation_id` | `TEXT NULL` | The provider's generation id; NULL when absent |
| `retry_count` | `INTEGER NOT NULL DEFAULT 0` | CHECK `>= 0` |
| `next_attempt_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `status` | `TEXT NOT NULL` | CHECK `IN ('awaiting_embedding', 'awaiting_repeat', 'rejected', 'applied')` |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_lesson_proposal_jobs_pending`: `(updated_at, verdict_id) WHERE status = 'awaiting_embedding'` (BTree partial)

---

### `memory.lesson_proposal_recovery`

Added in `20261005000000_learning_proposal_queue.sql`. Verdicts whose earlier proposal attempt failed on an
ambiguous dependency error and are reassessed once under the normal daily budget. The migration seeds a
row from every `memory.lesson_proposal_evidence` row with no `lesson_id` and a model other than `none`
created on or after `2026-10-01T13:02:13Z`, keeping the full evidence row as an immutable audit payload
before the current row is replaced; it makes no claim that every such row represented a valid rule. The
queue (`store/persistence/lessons/proposals/queue.rs`) marks a row `obsolete` when its verdict is no longer
in `memory.lesson_eligible_corrections_v`.

| Column | Type | Purpose |
|---|---|---|
| `verdict_id` | `BIGINT PRIMARY KEY` | FK → `memory.turn_verdicts(id)` ON DELETE CASCADE |
| `original_evidence` | `JSONB NOT NULL` | The full historical `lesson_proposal_evidence` row |
| `recovery_state` | `TEXT NOT NULL DEFAULT 'needs_reproposal'` | CHECK `IN ('needs_reproposal', 'reproposed', 'obsolete')` |
| `disposition_reason` | `TEXT NOT NULL DEFAULT ''` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

---



### `memory.lesson_proposal_guidance`

Added in migration `20261014170000_lesson_proposal_guidance.sql`. One row per correction and per
Claude Code memory file or project skill the lesson proposer was shown beside it (see
[PROJECT_KNOWLEDGE.md](PROJECT_KNOWLEDGE.md)). Not a foreign key to the verdict, so the record
outlives a pruned verdict.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `verdict_id` | `BIGINT NOT NULL` | The turn verdict the proposer examined |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` |
| `reference` | `TEXT NOT NULL` | Knowledge reference of the revision shown (`artifact:<revision>`); `UNIQUE (verdict_id, reference)` |
| `source_kind` | `TEXT NOT NULL` | `memory`, `skill`, `rule` or `agent` (the last two added in `20261014200000_lesson_placement.sql`; their `reference` is `file:<path>`) |
| `name` | `TEXT NOT NULL` | Frontmatter name, else the title |
| `relative_path` | `TEXT NOT NULL` | Path within the memory or skills directory, or `.claude/rules/…` / `.claude/agents/…` for a rule or agent |
| `similarity` | `DOUBLE PRECISION NULL` | Embedding similarity; NULL when the document matched on text |
| `cited` | `BOOLEAN NOT NULL` | The proposer's reason names the path, the file name without extension, or the skill name |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:** `lesson_proposal_guidance_project_created` on `(project_id, created_at)`.

When consolidation applies a confirmed `supersedes` or write-time `refines` relation, the evidence
rows of the archived lesson are re-pointed at the replacement (`lesson_id` update), so the
replacement is backed by the union of the corrections behind both.

### `memory.lesson_shape_findings`

Added in migration `20261014190000_lesson_shape_findings.sql`. One row per lesson that has been
checked for rule shape (`crates/mike-base/src/lesson_shape.rs`): a durable instruction in the
imperative with its trigger and what to do, not a status report about a session. The check runs
at write time in `POST /api/lessons` (the `record_lesson` tool), in the lesson proposer when it
creates a lesson, and as a scan over lessons that have no row yet on the proposer tick
(`crates/mike-lessons/src/lesson_proposer/shape_pass.rs`).

A lesson with an unresolved non-rule row (`resolution IS NULL`) is excluded from session
consolidation to daily (`state.project_lessons_waiting`), from
the proposer's auto-promotion, and, while it is still `raw`, from injection
(`list_injectable_lessons`). The shape pass rewrites it into one to four rules
(`resolution = 'rewritten'`: each rule is a new lesson at the same stage with a confirmed
`supersedes` relation of method `rewritten` to the original, and the original is archived as
`superseded` with its text kept), moves a status note out of lessons (`resolution =
'not_a_lesson'`: archived as `not_a_lesson`, and a `handover` note written to its session when it
has one), or gives up after three failed attempts (`resolution = 'kept'`). `kept` is also written
at once when the lesson is recorded while the `judge_lessons` toggle is off, and by the nightly upkeep
for a hold that has been open for 14 days.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT PRIMARY KEY` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `shape` | `TEXT NOT NULL` | CHECK `rule \| status \| over_length` |
| `detail` | `TEXT NOT NULL` | What the check found, with the offending input and its character position |
| `chars` | `INTEGER NOT NULL` | Length of the text in characters when checked |
| `found_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `attempts` | `INTEGER NOT NULL DEFAULT 0` | Failed rewrite attempts; the pass waits 2^attempts hours after each |
| `last_error` | `TEXT NULL` | |
| `last_attempt_at` | `TIMESTAMPTZ NULL` | |
| `resolution` | `TEXT NULL` | CHECK `none_needed \| rewritten \| not_a_lesson \| kept`; NULL = open |
| `resolved_at` | `TIMESTAMPTZ NULL` | Set exactly when `resolution` is |
| `replacement_lesson_id` | `BIGINT NULL` | FK → `memory.lessons(id)` ON DELETE SET NULL; the first rule a rewrite produced |

`rule_probability` (`20270101003000_lesson_changes.sql`) is how sure the decision model was that the text states a
rule, NULL when it was not asked.

**Constraints:** `lesson_shape_findings_resolution_consistent` (`resolution` and `resolved_at` are
both NULL or both set); `lesson_shape_findings_rule_needs_nothing` (`shape = 'rule'` exactly when
`resolution = 'none_needed'`). **Indexes:** `idx_lesson_shape_findings_unresolved` on
`(found_at, lesson_id) WHERE resolution IS NULL`.

### `memory.lesson_placements`

Added in migration `20261014200000_lesson_placement.sql`. The homes a learned lesson can have, one
row each: `rule` (a short constraint tied to files, proposed to the operator and never written by
mike), `skill` (a procedure for a recognisable situation, the only home that feeds skill drafts),
`agent` (who an agent is and how it decides, proposed to the operator and never written by mike),
`memory` (a fact or correction recalled when relevant) and `nowhere` (already covered, or not worth
keeping).

| Column | Type | Purpose |
|---|---|---|
| `id` | `SMALLINT PRIMARY KEY` | 1 rule, 2 skill, 3 agent, 4 memory, 5 nowhere |
| `code` | `TEXT NOT NULL UNIQUE` | |
| `description` | `TEXT NOT NULL` | |

### `memory.lesson_placement_failures`

Added in migration `20261014200000_lesson_placement.sql`. Failed placement attempts for one lesson
(the model call failed or its answer could not be stored). The placement pass
(`crates/mike-lessons/src/lesson_proposer/placement_pass.rs`) waits 2^attempts hours after each failure and
stops trying the lesson after the third; the weekly learning audit counts it as stuck.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT PRIMARY KEY` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `attempts` | `INTEGER NOT NULL DEFAULT 1` | |
| `last_error` | `TEXT NOT NULL` | |
| `last_failed_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

### `memory.lesson_placement_reviews`

Added in `20261016100000_lesson_placement_reviews.sql`, for the Proposals page (`/proposals`, routes under
`/api/proposals` in `crates/mike-lessons/src/api/proposals.rs`). The user's decision on a lesson placed as a rule or
an agent statement: `accepted` (the user wants it in the rule or agent file the page names) or `declined`.
A lesson with no row has not been decided; clearing a decision deletes the row. Nothing writes an accepted
proposal into a rule or agent file; the page shows the file and the text to add. Read and written by
`store/persistence/lessons/placement_proposals.rs`.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT PRIMARY KEY` | FK → `memory.lessons(id)` ON DELETE CASCADE |
| `decision` | `TEXT NOT NULL` | CHECK `IN ('accepted', 'declined')` |
| `decided_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Refreshed when the decision changes |

---


### `memory.lesson_proposer_daily_budget` counters

`maintenance_consumed BIGINT NOT NULL DEFAULT 0` was added in migration
`20261014230000_lesson_maintenance_budget.sql`. It counts the model calls the shape rewrite pass and
the placement pass reserved on the UTC day in `day`, apart from `consumed`, which counts the
correction proposer's calls. The audience pass reserves one per call too, and takes it off the count again when the
call got no answer at all (#1050). The ceiling for `maintenance_consumed` is the setting
`judge_lessons.maintenance_max_per_day`.

`finds_consumed BIGINT NOT NULL DEFAULT 0` was added in `20261231213008_lesson_proposer_finds_consumed.sql`.
It counts the calls the proposer reserved for finds, with `finish_check_lessons.max_per_day` as its ceiling.

### `memory.lesson_maintenance_refusals`

Added in migration `20261014230000_lesson_maintenance_budget.sql`. The latest refusal of a model call
for each lesson maintenance pass, overwritten on every refusal. `refused_at` feeds the
`llm_role_health` capability row on the home page; `logged_at` limits the matching info log line to
once an hour per pass.

| Column | Type | Purpose |
|---|---|---|
| `pass` | `TEXT PRIMARY KEY` | `shape`, `placement`, `audience` (since `20261230100005`) or `project_review` (since `20261231211100`) |
| `reason` | `TEXT NOT NULL` | `daily_budget` (the maintenance count reached its ceiling) or `provider_limit` (the call limiter refused the call) |
| `cap` | `BIGINT NOT NULL` | The daily ceiling in force at the refusal |
| `refused_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `logged_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When the refusal was last written to the log |

### `memory.lesson_kinds`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `code` | text NOT NULL UNIQUE |

### `memory.worked_example_support`

The view counts distinct independent source sessions per worked example. The proposer, prompt
selector and skill drafts read the same evidence. A correction to a source turn, a change of
project or an unresolved dispute can remove support on the next read. The example stays in
history even if it loses its last supporting turn.

### `memory.lesson_sources`

Lookup for `memory.lessons.source_id`: who recorded the lesson. Rows 1–3 seeded by the baseline;
`harvester` added by `20260613000001_memory_recall_schema.sql`, `directive` and `judge` by
`20260929000001_improvement_schema.sql`, `carry` by `20261006100000_fleet_run_records.sql` (sequence-assigned,
with `memory.carried_lessons`), `worked_example` by `20261231235300_worked_examples.sql`: a method that a
session proved, with topic `technique:<slug>`. A `raw` one is only found by a search. Joined wherever lessons are listed (`lessons/reads.rs`, `injectable.rs`,
`improvement/lesson_actions*.sql`, `memory.portable_lesson_v`).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `agent`(1) `operator`(2) `copilot`(3) `harvester`(4) `directive`(5) `judge`(6) `carry`(7).

---

### `memory.lesson_stages`

Lookup for `memory.lessons.stage_id` and for `memory.consolidation_actions.before_stage_id` /
`after_stage_id`. Seeded by the baseline. `memory.lessons` enforces `(stage_id = 4) = (archived_at IS NOT NULL)`;
only `daily` and `long_term` lessons are injectable.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `raw`(1) `daily`(2) `long_term`(3) `archived`(4).

---

### `memory.lesson_archived_reasons`

Lookup for `memory.lessons.archived_reason_id`. Rows 1–5 seeded by the baseline; `rejected_by_operator`
added by `20260929000001_improvement_schema.sql`, `not_a_lesson` by `20261014190000_lesson_shape_findings.sql`
(used by the shape pass, `lessons/shape_apply.rs`). `memory.lessons` requires `archived_reason_id = 1`
(`duplicate`) whenever `duplicate_of_id` is set.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | |

Seeded rows: `duplicate`(1) `expired`(2) `trimmed`(3) `superseded`(4) `operator`(5)
`rejected_by_operator`(6) `not_a_lesson`(7).

---




### `memory.pattern_assignments`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `corrected_turn_id` | bigint NOT NULL |
| `correction_item_id` | bigint NOT NULL REFERENCES memory.semantic_items(id) ON DELETE CASCADE |
| `qualification` | text NOT NULL |
| `qualification_ref` | text NOT NULL |
| `pattern` | text |
| `score` | double precision NOT NULL |
| `similarity` | double precision NOT NULL |
| `anchor_item_id` | bigint REFERENCES memory.semantic_items(id) ON DELETE SET NULL |
| `runner_up_pattern` | text |
| `margin` | double precision |
| `top_anchors` | jsonb NOT NULL |
| `floor_id` | bigint NOT NULL REFERENCES memory.semantic_floors(id) |
| `tagger_version` | text NOT NULL |
| `embedder_key` | text NOT NULL |
| `assigned_at` | timestamptz NOT NULL DEFAULT now() |

### `memory.pattern_candidates`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `status` | text NOT NULL DEFAULT 'open' |
| `cluster_version` | text NOT NULL |
| `embedder_key` | text NOT NULL |
| `floor_id` | bigint REFERENCES memory.semantic_floors(id) ON DELETE SET NULL |
| `window_start` | timestamptz NOT NULL |
| `window_end` | timestamptz NOT NULL |
| `member_item_ids` | bigint[] NOT NULL |
| `member_count` | integer NOT NULL |
| `session_count` | integer NOT NULL |
| `medoid_item_id` | bigint |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `decided_at` | timestamptz |
| `decision_note` | text |
| `named_pattern` | text |

### `memory.semantic_embedders`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `embedder_key` | text NOT NULL |
| `model` | text NOT NULL |
| `dim` | integer NOT NULL CHECK (dim > 0) |
| `chunk_max_chars` | integer NOT NULL CHECK (chunk_max_chars > 0) |
| `prefix_version` | text NOT NULL |
| `urls_seen` | text[] NOT NULL |
| `canary_version` | text NOT NULL |
| `canary_vectors` | jsonb NOT NULL |
| `status` | text NOT NULL DEFAULT 'current' |
| `first_seen_at` | timestamptz NOT NULL DEFAULT now() |
| `last_checked_at` | timestamptz NOT NULL DEFAULT now() |
| `copy_valid_from` | timestamptz |
| `copy_verify` | jsonb |

### `memory.semantic_floors`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `embedder_key` | text NOT NULL |
| `pair` | text NOT NULL |
| `quantile` | double precision NOT NULL CHECK (quantile > 0.5 AND quantile < 1) |
| `floor` | double precision NOT NULL |
| `n_pairs` | bigint NOT NULL CHECK (n_pairs > 0) |
| `p50` | double precision NOT NULL |
| `p95` | double precision NOT NULL |
| `p99` | double precision NOT NULL |
| `p999` | double precision NOT NULL |
| `sample` | jsonb NOT NULL |
| `builder_version` | text NOT NULL |
| `status` | text NOT NULL |
| `promoted_from_id` | bigint REFERENCES memory.semantic_floors(id) ON DELETE SET NULL |
| `computed_at` | timestamptz NOT NULL DEFAULT now() |

### `memory.semantic_items`

`trg_semantic_anchors_row_changed` (`20261120167210_semantic_anchors_row_changed.sql`) publishes `{table: "semantic_anchors", id, session_id: null, op}` on `proxy.row_changed` for each inserted row with `kind = 'anchor'` (written by `mike semantic anchors import` and by the worker's anchor carry). The semantic worker waits for it before it asks again for anchors to carry to its current embedder; turn and directive items stay silent.

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `kind` | text NOT NULL |
| `session_id` | bigint REFERENCES sessions.sessions(id) ON DELETE CASCADE |
| `operator_turn_id` | bigint REFERENCES memory.operator_turns(id) ON DELETE CASCADE |
| `project_id` | bigint |
| `request_id` | bigint |
| `origin_session_uuid` | uuid |
| `origin_turn_id` | bigint |
| `source_ref` | text NOT NULL |
| `pattern` | text |
| `text` | text NOT NULL |
| `text_chars` | integer NOT NULL |
| `embedding` | vector(768) NOT NULL |
| `embedder_key` | text NOT NULL REFERENCES memory.semantic_embedders(embedder_key) |
| `vector_source` | text NOT NULL |
| `builder_version` | text NOT NULL |
| `effective_at` | timestamptz NOT NULL |
| `recorded_at` | timestamptz NOT NULL DEFAULT now() |
| `data` | jsonb NOT NULL DEFAULT '{}'::jsonb |

### `memory.turn_outcomes`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `code` | text NOT NULL UNIQUE |

## Domain: `prompt_kinds`

Added in migration `20260620000001_prompt_kind.sql`. Classifies each operator turn's opening prompt into one of
eight kinds. Migration `20260722020000_prompt_kind_harness_families.sql` added the four harness-generated kinds
(`session-recap`, `background-event`, `compaction`, `analysis-probe`) and reclassified rows previously filed
under the `operator` catch-all whose `user_prompt` matched one of those families. Migration
`20260722400000_teammate_message_agent_wrapper.sql` extended `teammate-message` to also cover the
`<agent-message from="...">` subagent-report wrapper, alongside the `<teammate-message teammate_id="...">`
peer-session wrapper — both carry the same provenance (another agent wrote this, not the operator).

### `prompt_kinds.kinds` (vocab)

| `id` | `code` | Matches (LIKE on `user_prompt`) |
|---|---|---|
| 1 | `activity-label` | `Describe your most recent action in 3-5 words` |
| 2 | `hook-feedback` | `Stop hook feedback:` |
| 3 | `teammate-message` | `<teammate-message` OR `<agent-message from=` |
| 4 | `operator` | catch-all fallback |
| 5 | `session-recap` | `The user stepped away and is coming back` |
| 6 | `background-event` | `[SYSTEM NOTIFICATION - NOT USER INPUT]` |
| 7 | `compaction` | `This session is being continued from a previous conversation` OR `Summarize this portion of a Claude Code session transcript` |
| 8 | `analysis-probe` | `Analyze this Claude Code session and extract structured facets` OR `has the following stopping condition been satisfied` |

Classification is first-match-wins in id order 1, 2, 3, 5, 6, 7, 8, then `operator` (4) as the catch-all fallback
— the CASE order used by both the migration and the capture-side Rust INSERT
(historical `operator_turns.rs::write_prompt_kind_classification`).

Migration `20260924100000_prompt_classification_unified.sql` adds ids 10-17: `loop-wakeup`, `channel-wake`,
`task-notification`, `tool-loaded`, `mailbox-delivery`, `steering-payload`, `harness-authored`, `agent-lineage`.
Capture now classifies with `dossier::genuine::classify_prompt` (rule `a` templates, rule `c` agent id or
harness author, rule `envelope` from the unstripped last user message), not with a CASE over LIKE patterns;
the table above describes the historical matching only.

Migration `20261231212000_launcher_prompt_kind.sql` adds `launcher-prompt`, a prompt written by the program that
runs the session, and `20261231212001` adds rule `session`, for a prompt decided by how the session started
(a print run's user-agent, or the first prompt of a session a program launched). `20261231234500` adds rule
`person`: a person said that the operator typed the prompt, and no rule files it otherwise (#1088).

### `prompt_kinds.classifications`

One row per primary-lane `user_prompt` request that carries a prompt (grain: one row per `request_id`), written at capture whether or not the request opens an operator turn. Closed turns were backfilled by the migration. `rule` (`a`, `c`, `envelope`, `session`), `repeat_key` and `classifier_version` are NULL on rows written before migration `20260924100000`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `request_id` | `BIGINT NOT NULL` | FK → `requests.requests(id)` ON DELETE CASCADE; the turn's opening request |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE; denormalized for session-scoped queries |
| `kind_id` | `BIGINT NOT NULL` | FK → `prompt_kinds.kinds(id)` |
| `classified_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_pk_classifications_request_id`: `request_id` (BTree)
- `idx_pk_classifications_session_id`: `session_id` (BTree)
- `idx_pk_classifications_kind_id`: `kind_id` (BTree)
- `idx_pk_classifications_session_kind`: `(session_id, kind_id)` (BTree) — primary read path
- `uq_pk_classifications_request_id`: UNIQUE `request_id` — one classification per opening request

---

## Domain: `session_judges`

Added in migration `20260625000002_session_judge.sql` (GitHub issue temet-ai/mike-private#24). Per-session LLM-judge outcome and
quality score, distinct from `memory.operator_turns.judge_model`/`judge_rubric_version` above (that pair
labels one turn; this domain scores a whole session).

### `session_judges.outcomes` (vocab)

Seeded: `unknown` (1), `success` (2), `partial` (3), `failure` (4). `unknown` is id=1 — the safe default.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Outcome code |

### `session_judges.verdicts`

Grain: one row per judge run per session. Re-runs under the same `(session_id, judge_model, rubric_version)`
**append** a new row rather than overwriting — the full judge history is preserved for auditing, and
`mike.session_quality_v` (below) surfaces only the latest per session via `DISTINCT ON`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `outcome_id` | `BIGINT NOT NULL` | FK → `session_judges.outcomes(id)` |
| `quality_score` | `NUMERIC(4,3) NULL` | CHECK NULL or `0 <= score <= 1`; NULL when the judge produced no numeric score |
| `rationale` | `TEXT NULL` | Free-text justification from the judge; full text, never truncated |
| `judge_model` | `TEXT NOT NULL` | OpenRouter model id that produced this verdict |
| `rubric_version` | `INTEGER NOT NULL` | CHECK `>= 1` |
| `judged_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `mode` | `TEXT NOT NULL DEFAULT 'live'` | `live` (the production judge; every row before migration `20260925000500`), `shadow` or `eval` (a `mike eval run --role session_judge` item). Every reader of "the session's verdict" filters `mode = 'live'`; `tests/schema/session_verdict_readers.rs` keeps it so |
| `end_turn_id` | `BIGINT NULL` | The ending turn (the last settled genuine operator turn) the end label applies to; no FK |
| `end_label` | `TEXT NULL` | `done`, `closed_in_frustration`, `cut_off_neutral`, `fleet_seat`, `program_run` (`20261231211302`, #695) or `unclear`; an operator gold `session_end` label in `eval.labels` wins at read time |
| `end_source`, `end_rule`, `end_confidence`, `end_evidence` | `TEXT NULL` | `llm` or `deterministic`; the rule that decided it (`program-v1` for a session a program started, `fleet-seat-v1`; `done-v1` only on rows written before 2026-11-25, since the judge no longer applies it); the confidence; the full evidence quote |
| `failure`, `failure_tags`, `severity` | `TEXT`, `TEXT[]`, `TEXT` | What went wrong, up to three tags from the labelling-rubric vocabulary, and how badly |
| `rubric_id`, `slices`, `as_of`, `digest_version`, `input_text`, `llm_output` | | The v3 judge's rubric, the dossier render it read (whole) and its raw output |
| `generation_id`, `cost_usd`, `prompt_tokens`, `completion_tokens`, `latency_ms` | | The call's usage |

A closed-in-frustration end label on a settled ending turn makes `project_turn_outcomes` write that turn
as `abandoned` / `outcome_source = 'frustration_close'` (the only place `abandoned` is written), and
`COUNTS_AS_CORRECTION_SQL` (`operator_turns/correction.rs`) counts it as a correction in
`list_corrected_turns`, `recall_project_context` and the outcome summary.

**Indexes:**
- `idx_sj_verdicts_session_id`: `session_id` (BTree)
- `idx_sj_verdicts_outcome_id`: `outcome_id` (BTree)
- `idx_sj_verdicts_session_judged_at`: `(session_id, judged_at DESC)` (BTree) — primary read path, feeds `session_quality_v`
- `idx_sj_verdicts_session_model_rubric`: `(session_id, judge_model, rubric_version)` (BTree, not unique) — "already judged under this model+rubric?" probe; re-runs must append, not collide

### `session_judges.attempts`

Added in migration `20260921000002_session_judge_attempts.sql`. Grain: one row per
`(session_id, judge_model, rubric_version)` the session judge has called the LLM for, whether or not the
call produced a verdict. `session_judges.verdicts` cannot answer "did we already try?" because an
`unknown` outcome writes no overview and a repeat attempt appends no row, so before this table a session
with an `unknown` verdict and a NULL overview was re-selected and re-judged on every poll (about 16,000
calls in a week for 143 verdict rows). `fetch_sessions_needing_judgment` now selects a session only when
it has no attempt row, has operator turns newer than `last_attempt_at`, or its last attempt failed and
the backoff has elapsed.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE; leads the primary key, so it is also the FK index |
| `judge_model` | `TEXT NOT NULL` | OpenRouter model id the attempt used |
| `rubric_version` | `INTEGER NOT NULL` | CHECK `>= 1` |
| `last_attempt_at` | `TIMESTAMPTZ NOT NULL` | When the latest attempt began, captured before the digest is read so an operator turn landing mid-call still compares as newer |
| `attempt_count` | `INTEGER NOT NULL DEFAULT 1` | CHECK `>= 1`; every attempt, successful or not |
| `consecutive_failures` | `INTEGER NOT NULL DEFAULT 0` | CHECK `>= 0`; attempts in a row that ended without what the judge owed (LLM error, breaker trip, failed verdict insert); reset by the next clean attempt; drives the backoff (5 minutes doubling, capped at 24 hours) |
| `last_digest_sha256` | `BYTEA NULL` | SHA-256 of the system prompt, a NUL separator, and the final user digest (including related-session context), scoped to this session/model/rubric. NULL until a successful judgment is recorded after the column was added. |

**Primary key:** `(session_id, judge_model, rubric_version)`. A refused call (budget or rate limit) records no
attempt, because the refusal is not the session's fault.

Migration `20260925010000_session_judge_attempt_digest.sql` adds repeat detection. Before the
LLM call, `skip_repeated_digest` compares the hash with the last successfully judged input.
A match advances only `last_attempt_at` (never backwards), skips the LLM, and leaves attempt
and failure counts unchanged. `record_judged_digest` records the hash only after the verdict
handling succeeds. A failed repeat check logs a warning and proceeds with judging; this is
not a global cache or a guarantee that every repeated call is suppressed.

**Seed:** the migration inserts one row for every `(session, model, rubric)` whose latest verdict is
`unknown`, with `last_attempt_at` set to that verdict's `judged_at`. Sessions with a known verdict are not
seeded, so an owed overview backfill still happens once.

---

## Domain: `llm`

Added in migration `20260829000002_llm_calls.sql`
(`artifacts/2026-08-29/llm-cost-and-signal-plan.md`, "Recording what calls
cost"). Records one row per outbound OpenRouter call from every LLM caller in
the process (the steerer fleet, the session judge, the turn-judge worker, the
lesson-relations proposer) — cost, tokens, and the full request body, so a
call can be read back off the live system after the fact instead of only
being visible on the wire at call time.

### `llm.calls`

Grain: one row per outbound OpenRouter call, including refused and failed
attempts, not only successes — a refusal or a truncation still explains part
of "why did the calls stop" and is worth keeping. No FK on `session_id` /
`steerer_id` / `operator_turn_id`: a call can be recorded before or after the
row it refers to exists, and a foreign key here would let a recording failure
fail the call it is trying to record, which this table's write path never
allows.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `role` | `TEXT NOT NULL` | CHECK `steerer \| session_judge \| judge_worker \| lesson_relations \| eval \| lesson_proposer`. `eval` added by `20260925000000_llm_calls_role_eval.sql`; `lesson_proposer` (the JC21 lesson proposer, `crates/mike-lessons/src/lesson_proposer/`) by `20260929000001_improvement_schema.sql`, alongside the matching widening of `llm.daily_spend.role` below (its `AFTER INSERT` trigger copies `NEW.role` verbatim, so a role `llm.calls` accepts but `llm.daily_spend` does not fails every insert of that role, not just a read) |
| `model` | `TEXT NOT NULL` | OpenRouter model id |
| `generation_id` | `TEXT NULL` | OpenRouter response `id`; a cross-reference fingerprint only, deliberately not indexed |
| `prompt_tokens` | `INTEGER NULL` | |
| `completion_tokens` | `INTEGER NULL` | |
| `reasoning_tokens` | `INTEGER NULL` | `usage.completion_tokens_details.reasoning_tokens` |
| `cached_tokens` | `INTEGER NULL` | `usage.prompt_tokens_details.cached_tokens` |
| `cost_usd` | `DOUBLE PRECISION NULL` | `usage.cost` |
| `latency_ms` | `INTEGER NULL` | |
| `outcome` | `TEXT NOT NULL` | CHECK `ok \| http_error \| timeout \| truncated \| transport_error \| refused_ceiling \| refused_rate \| refused_spend`. `transport_error` (since 2026-10-13) is a call that never got an HTTP status: connection failures, and every failure of the local `codex` transport |
| `http_status` | `INTEGER NULL` | |
| `session_id` | `BIGINT NULL` | No FK — see grain note above |
| `steerer_id` | `BIGINT NULL` | No FK — see grain note above |
| `operator_turn_id` | `BIGINT NULL` | No FK — see grain note above |
| `request_body` | `JSONB NULL` | Added in `20260902000001_llm_calls_request_body.sql`. The full outbound request body (system + messages + parameters) exactly as sent, captured once by `crates/mike/src/llm/openrouter.rs` and stored unchanged — never a slice or a summary. `NULL` on rows predating this column and on refused calls, which never build a body in the first place. This is what lets the session judge's related-sessions block (the neighbour-session context spliced into the judge prompt) be read back off the live system after the fact. |
| `actor` | `TEXT NULL` | Added in `20261216063401_llm_calls_actor.sql` (#634). The part of mike that made the call for a session: a decision point, a judge, a steerer or the roster side call, one of `session_state::actors::SESSION_ACTORS`. Set from the client's `LlmCallContext` beside `session_id`; `NULL` on calls made for no session and on rows before the column. |
| `machine_uuid` | `UUID NULL` | Added in `20261014130000_llm_worker_leases.sql`. The `machine_uuid` from `machine.json` of the proxy that made the call, filled by `PersistHandle::insert_llm_call`. `NULL` on rows recorded before the column existed and on rows from a proxy with no machine identity file. Not indexed: the per-machine audit reads a bounded time window through `idx_llm_calls_created_at`. |
| `boot_id` | `BIGINT NULL` | Added in `20261217100000_llm_calls_boot_settings_version.sql` (#633). The `state.boots` id of the process that made the call (`mike_state::boot::current_boot()`), set by `PersistHandle::insert_llm_call`. No FK, no index; NULL on older rows |
| `settings_version` | `BIGINT NULL` | Same migration. The version of the settings in force when the call was made (`in_force.version()` on the handle). No FK, no index; NULL on older rows |

Migration `20261114180000_llm_decisions.sql` widens the `role` CHECK (and `llm.daily_spend.role`'s) with `decision`, the role of every call to OpenRouter's Decisions endpoint, widens the `outcome` CHECK with `schema_error` (a reply that did not parse into typed answers, recorded before the error is returned), and adds `response_body JSONB NULL`: for role `decision` the typed answers, or the unparsed reply on a schema error. The full record of each decision is `decisions.records` below.

Migration `20261216063401_llm_calls_actor.sql` (#634) widens the `outcome` CHECK with `refused_session_cap`, a call the client refused because its session had made `session_actors.daily_call_cap` calls in 24 hours (validated by `20261216063403`); `decisions.records.outcome` gains the same value (`20261216063406`, validated by `20261216063407`).

Migrations `20261231210006`–`20261231210007` add and validate `refused_admission` on both
tables. This records a refusal before provider dispatch when shared admission could not establish
permission, including an unavailable database. It does not count as an outbound attempt.

**Indexes:**
- `idx_llm_calls_created_at`: `created_at` (BRIN) — append-only time series
- `idx_llm_calls_role_created_at`: `(role, created_at)` (BTree) — backs the per-role spend rollup behind `GET /api/llm/spend`
- `llm_calls_session_created_idx`: `(session_id, created_at) WHERE session_id IS NOT NULL` (`20261216063402`, built concurrently) — the session view's 24-hour call count and the session-actors figure

**Function** `state.session_actor_figures(p_from timestamptz, p_to timestamptz) RETURNS TABLE(measure text, value bigint)` (`20261216063405`, replaced by `20261231210500`, `20261231211200`, `20261231212600`, `20261231218000` and `20261231230300`, #634): what the parts that act on a session did in a period, from `decisions.records` and `llm.calls`, so a period before the `actor` column reads the same way as one after. Measures: `calls_on_unattended_kinds` (judge and lesson-supply calls on print, ask_kit, wright_engineer, codex and agy sessions), `calls_after_quiet_day` (the same calls made more than 24 h after the session's previous request, without `supply_verdict`, whose pass takes an item however long its session has been quiet); both leave out the verdicts `supply_verdict_history` gives on old sessions. Further measures: `turns_judged_twice` (turns with more than one live verdict for one bundle, the first in the period), `lesson_questions_repeated_in_context` (lesson-supply questions about a lesson already asked about in the same session context), `session_calls_without_session` (calls whose actor acts on one session and that carry no session; since `20261231212600` only the actors that still exist are counted), `max_calls_one_session_24h` (the most `llm.call_attempts` of one session in the 24 hours up to a call of the period, without the actors admission leaves out) and `daily_call_cap` (the setting in force). Its actor list mirrors `SESSION_ACTORS`, checked by `session_actor_names_match_figure_sql`.

**Function** `state.milestone_measures(p_from timestamptz, p_to timestamptz) RETURNS TABLE(measure text, value numeric, detail jsonb)` (`20261217100002`, #633): the milestone's measures for a period, STABLE, no stored baseline. Rows: `repeated_blocks` and `repeated_block_sessions` (`requests.injected_blocks` rows with `repeat_of_request_id`); `calls_on_unattended_kinds`, `calls_after_quiet_day`, `turns_judged_twice`, `lesson_questions_repeated_in_context`, `session_calls_without_session`, `max_calls_one_session_24h` (from `state.session_actor_figures`); `unresolved_sessions` (`detail`: reason to sessions) and `misplaced_sessions` (from `projects.unresolved_breakdown`); `steerer_repeats_after_restart`, `steerer_repeats_other_times`, `turn_judge_repeats_per_hour_after_restart`, `turn_judge_repeats_per_hour_other_times` (`detail` per machine: `{repeats, hours}`; calls with no machine sit under `unknown`). "After restart" is the 30 minutes after a `state.boots` start on the call's machine. Reader: `crates/mike-base/src/store/persistence/state/milestone_measures.rs`, served by `GET /api/state/measures`.

**Read path:** `GET /api/llm/spend` (`crates/mike/src/api/handlers.rs::get_llm_spend`) serves the three aggregate rollups (`llm_spend_by_day` / `_by_model` / `_by_role`) — cost, call count, and token totals grouped by day/model/role, never per-row bodies. There is no per-call listing route; reading one call's `request_body` (or any other single-row field) is a direct SQL read against `llm.calls`, e.g. with `psql`.

### `llm.daily_spend`

Added in migration `20260928110000_llm_daily_spend_rollup.sql`. A per-`(day, role, steerer_id, model)`
rollup of `llm.calls`, kept exact by an `AFTER INSERT` trigger (`trg_llm_calls_daily_spend`) rather
than computed at read time: `llm_spend_by_day_caller` measured at 45ms for a 30-day window over
~65k rows on a plain `SeqScan` that grows linearly with table size, already over the 50ms `read`
tier budget in `.claude/rules/rust-database-reliability.md` for a 90-day window. Every
`GET /api/llm/spend` and `GET /api/usage/openrouter` read now scans this table (at most a few
dozen rows per day) instead of `llm.calls` directly. `day` is the UTC calendar day of
`llm.calls.created_at`. `steerer_id` carries no foreign key, for the same reason `llm.calls.steerer_id`
has none — a call can be recorded, and this rollup must still update, whether or not the steerer
row it names exists right now.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `day` | `DATE NOT NULL` | UTC calendar day |
| `role` | `TEXT NOT NULL` | Same CHECK set as `llm.calls.role`, kept in lockstep by the migration that widens either |
| `steerer_id` | `BIGINT NULL` | No FK — see above |
| `model` | `TEXT NOT NULL` | |
| `call_count` | `BIGINT NOT NULL DEFAULT 0` | |
| `cost_usd` | `DOUBLE PRECISION NOT NULL DEFAULT 0` | |
| `prompt_tokens` / `completion_tokens` / `reasoning_tokens` | `BIGINT NOT NULL DEFAULT 0` each | |
| `failed_count` | `BIGINT NOT NULL DEFAULT 0` | Rows where `outcome NOT IN ('ok', 'truncated')` |

**Indexes:** `idx_daily_spend_natural_key` (UNIQUE, `NULLS NOT DISTINCT`) on `(day, role, steerer_id, model)`
— the trigger's `ON CONFLICT` target, and the reason `NULLS NOT DISTINCT` is needed: `steerer_id`
is `NULL` for every `session_judge`/`judge_worker`/`lesson_relations`/`eval`/`lesson_proposer` call,
which never carries a steerer, and a plain `UNIQUE` treats each `NULL` as distinct.

### `llm.worker_leases`

Added in migration `20261014130000_llm_worker_leases.sql`. One row per LLM worker role, naming the
one machine that runs that role against this database. Two proxies that share a capture database
(for example the Mac and the Linux host `omit`) would otherwise each run every judge, steerer and
proposer and duplicate or collide on their work.

| Column | Type | Purpose |
|---|---|---|
| `role` | `TEXT PRIMARY KEY` | An `llm.calls.role` value: `steerer`, `session_judge`, `judge_worker`, `eval`, `lesson_proposer`, `lesson_relations`; or the name of a scheduled job that runs on one machine per database (`learning_audit`, `usage_audit`; see `crates/mike/src/scheduled_jobs`); or `knowledge_embedding`, the project-knowledge embedding sweep (`crates/mike-knowledge/src/embed_worker/knowledge.rs`). No CHECK, so a role needs no migration to be leased |
| `machine_uuid` | `UUID NOT NULL` | The machine that owns the role, from its `machine.json` |
| `heartbeat_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Database-clock time of the owner's last claim or renewal |

**Claim:** `PersistHandle::claim_llm_worker_lease` runs one `INSERT … ON CONFLICT (role) DO UPDATE …
WHERE holder = me OR heartbeat_at < now() - timeout` and reports whether a row was written. The
timeout is the larger of 180 seconds and three times the worker loop's interval. A proxy that does
not hold the lease skips the role's tick and logs it at debug level. A proxy with no machine
identity file runs every role unleased. The holder renews when a worker asks after half the
timeout has passed (90 seconds at the 180-second floor). A proxy that does not hold the lease runs no
claim: it reads the holder and its heartbeat age with `PersistHandle::llm_worker_lease_holder` and
keeps the answer until that heartbeat would expire (at least 5 seconds), so it claims only a free,
own or lapsed lease. A refused claim still locks the row and flushes a commit; a read does neither. Before
2026-11-23 every machine claimed every role every 60 seconds, and about three claims in four were
refusals.

**Down or behind holder taken over (#628, #687):** the claim also takes the row when its holder is
in this machine's yielding list: the machines `state.machine_beat` marks `stale` and the machines
`state.machine_build` marks `behind` (`PersistHandle::machines_yielding`), read at most once every
30 s (`worker_leases/gate.rs`, `YIELDING_LIST_FOR`). A machine that does not hold the lease does not
wait out such a holder's heartbeat either. A machine whose newest boot has no heartbeat is never
stale. A machine that finds itself behind hands back every role it holds and claims none until its
newest boot runs the newest build, and logs the change once (`gate::behind`).

**The gate (#628):** before it claims, `worker_role_admission` (`store/persistence/worker_leases.rs`)
asks whether this machine may hold the role at all:

- When this machine's last successful heartbeat is more than 120 s old (`FENCE_AFTER_SECS`), it holds
  no role until a beat succeeds; the change is logged once each way.
- `gate::may_hold` decides from the role's need in the registry `crates/mike-base/src/worker_roles.rs`
  (`worker_roles::spec`) and this machine's `projects.machine_capabilities`: `Yes`, `Unknown` (an older
  build's machine, a capability not probed yet, a model setting that resolves to nothing) or
  `No(reason)`. A model role reads `No` when its model in force cannot run here, or when the role's
  or the provider's breaker (`role:<role>`, `provider:<name>` in `state.llm_links`) has been failing
  for 10 minutes or more. The verdict is kept 30 s per role and dropped when this machine records
  capabilities.
- On `No` the machine hands the role back: it deletes its own row (`release_llm_worker_lease`), logs
  it once, and does not claim. `Yes` and `Unknown` go on to the claim.

`machine_state::join` deletes this machine's rows for roles not in `worker_roles::names()` at every
start, and `20261209100006_dead_worker_leases.sql` deleted the `compressor_loop` and `wright_repair`
rows, roles no build runs.

**Usage limit:** while this machine's Claude calls are held back after a usage-limit refusal
(`llm::claude::limit::GATE`), it neither claims nor renews the lease of a model role
(`holds_llm_role`), so the lease lapses and a machine whose account still has allowance takes the
role over.

**Read path:** `GET /api/capabilities` row `llm_worker_lease` lists the roles this machine holds and
the roles another machine holds, with that machine's uuid and heartbeat age.

---

## Domain: `decisions`

Added by `20261114180000_llm_decisions.sql` (#229). Owned by the `llm` module of mike-base (`crates/mike-base/src/llm/decisions/`); other modules write labels through its functions. Nothing prunes these tables: `crates/mike-base/src/llm/decisions/retention_tests.rs` fails if any code or migration deletes from them.

### `decisions.records`

One row per call at a decision point, for every outcome, written by `Decider` (`recorded.rs`, `deferred.rs`) after the reply is read. Rows from before 26 December 2026 name Jev (`typesafe/jev-…`), an outside model on OpenRouter; later ones name mike's own model (`local/…`), whose cost is 0.

| Column | Type | Notes |
|---|---|---|
| `id` | `BIGSERIAL PRIMARY KEY` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `point` | `TEXT NOT NULL` | The decision point, such as `turn_judge`, `lesson_supply` or `fleet_effort`; CHECK `point ~ '^[a-z][a-z0-9_]{1,62}$'`. The registered points are `POINTS` in `crates/mike-base/src/settings/meta_decisions.rs` and `FLEET_POINTS` in `crates/mike-base/src/settings/meta_decisions_fleet.rs`; rows of other points are history |
| `mode` | `TEXT NOT NULL` | CHECK `IN ('shadow', 'on', 'replay', 'cli')` |
| `question_set`, `question_set_hash` | `TEXT NOT NULL` | The point's question-set name (bumped with every wording change) and the first 8 bytes of the SHA-256 of the questions sent |
| `thresholds` | `JSONB NOT NULL DEFAULT '{}'` | The thresholds the caller composed with, such as `{"hold_below": 0.3}` |
| `model_requested` | `TEXT NOT NULL` | The model named in the request |
| `state`, `questions`, `request_body` | `JSONB NOT NULL` | The request, verbatim: the facts sent, the typed questions and the whole body |
| `outcome` | `TEXT NOT NULL` | CHECK `IN ('ok', 'http_error', 'timeout', 'transport_error', 'schema_error', 'refused_ceiling', 'refused_rate', 'refused_spend', 'no_key')` |
| `error`, `response_raw` | `TEXT NULL` | The error text and the reply exactly as received, kept when it does not parse |
| `answers` | `JSONB NULL` | Parsed answers with every probability and confidence |
| `question_refusals` | `INTEGER NOT NULL DEFAULT 0` | How many questions Jev declined; 0 for mike's own model |
| `served_model`, `provider`, `generation_id` | `TEXT NULL` | What served the call |
| `usage` | `JSONB NULL` | Token usage |
| `cost_usd` | `DOUBLE PRECISION NULL` | Cost of the call in US dollars |
| `latency_ms`, `http_status` | `INTEGER NULL` | |
| `composed` | `JSONB NULL` | Set by the caller afterwards: the verdict and its reason |
| `applied` | `TEXT NULL` | What the caller did with the answer. CHECK `IN ('sent', 'held', 'woken', 'warned', 'passed', 'chosen', 'skipped', 'suggested', 'ordered', 'labelled', 'pushed_back', 'let_through', 'none')` |
| `fail_open` | `BOOLEAN NULL` | Whether a failure sent the caller down the path it had before the layer |
| `facts_version`, `facts` | `INTEGER NULL`, `JSONB NULL` | The steering facts the state was built from |
| `session_id`, `operator_turn_id`, `request_id`, `fleet_run_id`, `check_receipt_id`, `project_id` | `BIGINT NULL` | Subject ids; none has a foreign key |
| `evaluation_uuid`, `intervention_uuid`, `message_uuid`, `machine_uuid` | `UUID NULL` | The steering evaluation and intervention, the mail message, and the machine that made the call |
| `seat`, `commit_sha` | `TEXT NULL` | The fleet seat and the commit the decision concerns |
| `source_ref` | `TEXT NULL` | Unique when set; replays and imports use it to stay idempotent |

Indexes: `idx_decision_records_point_created` `(point, created_at)`; `idx_decision_records_chosen_point_created` `(point, created_at)` where `applied = 'chosen'`, for the outcome labellers; `idx_decision_records_evaluation` on `evaluation_uuid` where set; unique `idx_decision_records_source_ref` on `source_ref` where set.

### `decisions.outcomes`

Labels for records, many per record and never overwritten. The hourly `decision_labels` worker writes downstream labels from supplied-item verdicts, lesson and placement reviews, later checks, project or thread changes and a Claude model's second answers ([`DECISION_LABELS.md`](DECISION_LABELS.md); see "Decision points: where each outcome comes from" in [`ARCHITECTURE.md`](ARCHITECTURE.md)).

| Column | Type | Notes |
|---|---|---|
| `id` | `BIGSERIAL PRIMARY KEY` | |
| `record_id` | `BIGINT NOT NULL` | FK → `decisions.records(id)` |
| `label` | `TEXT NOT NULL` | CHECK `btrim(label) <> ''` |
| `label_source` | `TEXT NOT NULL` | CHECK `btrim(label_source) <> ''`; for example `hand_verdict`, `message_anchor`, `second_answer` |
| `evidence` | `JSONB NOT NULL DEFAULT '{}'` | |
| `labelled_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Indexed |
| `writer` | `TEXT NOT NULL` | Who wrote the label. CHECK `IN ('operator', 'git', 'session', 'code', 'claude', 'jev', 'our_model', 'silence', 'mixed', 'unknown')`. The trigger `trg_outcomes_label_writer` fills it from `decisions.label_writers` when an insert leaves it out: `silence` when the label is the source's `silent_label`, else its `writer` |

UNIQUE `(record_id, label_source, label)`, so sources that disagree are all kept.

### `decisions.label_writers`, `decisions.retired_labels` and the view `decisions.labels`

`decisions.label_writers (label_source PRIMARY KEY, writer, whole_point, silent_label)` says who writes each source's labels; `mixed` means the SQL that copies verdicts writes the writer itself, and `unknown` that nobody can show who gave the label, which then counts in no rate. No source has the writer `operator` since `20270101012900`; a row that claimed him without proof keeps that in `evidence.claimed_writer`. `silent_label` is the label a source gives when nobody did anything in the days it waits (`right` for `lesson_operator_verdict`, `wrong` for `operator_merge` and `operator_status_change`), and a source that has one cannot be `whole_point` (`label_writers_silence_is_one_sided`). `decisions.retired_labels (point, label_source, reason)` lists the sources that are no longer read. `decisions.labels` is one row per label without the retired ones and without those of `mode = 'replay'` records: `record_id`, `point`, `decided_at`, `is_right`, `label_source`, `writer`, `not_by_jev`, `whole_point`, `writer_rank`, `labelled_at`. `not_by_jev` is true for a label that counts as proof: it is false for `jev`, `our_model`, `mixed` and `unknown`; `whole_point` is false for a source that can only say right, can only say wrong, or labels only calls that are harder or easier than the rest; `writer_rank` puts the operator first, Jev after the others, then `silence`, and `our_model` last (`20261231231300`, #1075).

### `decisions.lesson_receipts`, `decisions.lesson_receipt_log` and `decisions.lesson_receipt_sources`

`20261231236000`, #718. What a session did with a supplied lesson, card or topic, read from its own tool calls and from no model. Written by the `lesson_receipts` worker (`crates/mike-lessons/src/lesson_receipts/`). `lesson_receipts` has the receipt in force, one row per `supplied_item_id`. `lesson_receipt_log` has every `revision`, with `superseded_at`.

| Column | Meaning |
|---|---|
| `verdict` | `used`, `ignored` or `not_applicable`. NULL is a mask, never a no; `unsettled` then says what is missing: `not_exposed`, `no_capture`, `no_checkable_action`, `already_doing`, `told_by_prompt`, `conflict`, `opportunity_unclear`, `adherence_unknown`, `accessed_only` |
| `available_at` | When it could first be used. Live: when it was written. The first receipt of an item whose window had closed before its source was installed: that close plus 30 minutes. So is the first receipt of a newer version of a source, as long as it takes no earlier answer back. Any other revision: when it was written |
| `writer`, `source`, `source_key` | `session`; the extractor with its version, a row of `lesson_receipt_sources`; the tool call (`tool:<id>`) or turn (`turn:<id>`) that shows it |
| `exposed_at` | When the first answered request that carried the item was sent. NULL: the session never saw it |
| `applicable`, `followed`, `before_supply`, `accessed`, `action_failed` | Each NULL when not known. A session that already did it is never `used`. Whether the operator corrected the work is not in a receipt: see `decisions.corrected_supplies` |
| `both_ways` | Whether the lesson's text lets code see that it applied and also that it did not. A lesson that only names a command can only ever show that it applied, and one about a moment that code cannot pin down only that it did not. `applicable` of such a lesson must not teach whether lessons apply |

`evidence` also says, for a lesson with an exact moment, whether that moment came in a tool call or came nowhere (`moment_came`), whether anything the lesson names is in a prompt or a call of the window (`names_seen`), and, for a lesson that orders one command before that moment, whether it was run or missed (`acted`). A key that is not there is not known. `lesson_candidate_receipts.evidence` has the first two. `change_event` is there when only the change record shows that a call pushed or committed. The view `decisions.proven_git_moves` says which events count: git's own output names the pushed commit, or that session's `fleet_commit` answer names it as pushed. An author that a model chose or that was inferred never does. The tool call stays the proof (`source_key`), and once the event leaves the view the receipt is read again.

As of time t, read the log: `verdict IS NOT NULL AND available_at <= t AND (superseded_at IS NULL OR superseded_at > t)`, at most one row per item. A trigger refuses a changed receipt without the next revision, and a revision that is available before the one it replaces.

The view `decisions.independent_supply_verdicts` is what lessons are judged on. It has the supplies that a receipt settled: no model's verdict and no check by hand, because `hand_checked_by` is free text and nothing proves who wrote it. A receipt that a check by hand contradicts is left out. Lessons are counted, trimmed, retired and reviewed on it. A receipt that is `used` and `corrected` reads `came_back` there, which counts as followed and as corrected, and one that is `ignored` and `corrected` reads `corrected_anyway`. Neither occurs until something writes `corrected`; whatever does puts the operator's words in `evidence` under `correction`.

The view `decisions.corrected_supplies` (`20270101013510`) has `supplied_item_id` and `corrected_at` for each supply on which the operator says that his next message corrected the work. The proof is a blind check of the question `next_message_corrects_memory` about that one supply, looked at again on every read. His yes stops counting when its proof falls, when he also said no, when another message answers the turn, when a program wrote the turn's prompt, or when a turn it was read from is left out. The message he was shown is the `request` in `decisions.snapshots.sources`. With such a yes, `decisions.independent_supply_verdicts` gives `came_back` for a receipt of `used` and `corrected_anyway` for one of `ignored`, available from the later of the two; a receipt of `not_applicable` stays as it is. A supply that is not in the view is not known to be corrected.

### Model-specific lesson delivery

Migration `20270101020000` adds stage `model_need` for an otherwise selected hint.
`chance` is the probability of offering it and `drawn` records the choice. The request and
`lesson_draw_outcomes.delivered` show whether it arrived. `action_succeeded` records the
last matching call's result when known. `decisions.lesson_task_families` resolves the issue,
run or parent work and client group for both assignment and review.

### `decisions.lesson_draws` and the view `decisions.let_through_lessons`

`20261231236000`, #718. `lesson_draws` has one row for each held lesson that the let-through draw could send, `drawn` or not, with its `stage` and `chance`. Stage `step` (`20270101014370`) is a lesson held after a tool step: at most one row per session, context and lesson (a unique index), written before the lesson goes out, and none when another draw already had the lesson in that context. The supply a draw became is the `memory.supplied_items` row with the same `decision_attempt`, lesson and chance, and nothing else links them. Draws from before supplies carried an attempt are added once by the `lesson_receipts` worker with the stage `legacy`, and have no known result. `let_through_lessons` is one row per drawn lesson: its supply, when it was exposed, and its `verdict`, `writer` and `hold_was_right` (the session did not use it). A check by hand is shown there with the writer `unknown`, which no rate counts. A draw that never reached a request stays, with no supply.

`decisions.verdict_writer(model, by_hand)` gives the writer of a supply verdict, and `decisions.one_writer(writers[])` the writer of a label drawn from several: `our_model` as soon as one of them is by a `local/` model, else `jev` as soon as one is Jev's.

### `decisions.lesson_draw_outcomes`

`20261231236400`, #714 and #718. What the session did after a draw of `lesson_draws`, one row per draw, `drawn` or not, both read the same way by the `lesson_receipts` worker (`lesson_receipts/draws.rs`). The window is the turn of the request the decision was made for (`decisions.attempt_requests`) and the machine turns after it. It never depends on whether the lesson arrived, so a delivery that failed stays in its group.

- `orders`, `bans`, `names_moment`: what the lesson's text lets the reader look for. Known before the draw.
- `did`, `broke`, `came_up`: the session ran what the lesson orders, ran what it bans, or came to its moment. `false` needs a whole capture. It is a fact about the session, not that it ignored a lesson.
- `did_before`, `told`: it had done so before the draw, or the opening prompt named it.
- `delivered`: this very draw put these words into a request that completed. `reached_otherwise` and `reached_later`: the same words reached the same agent through another decision, in the window or after it. NULL when a supply does not say which words or whose decision it was.
- `later_requests`, `did_later`, `broke_later`: the same up to the end of the session's context, once that has ended or the session was quiet for a day. A supply on the way does not end it, since that would end only one of the groups.
- `censored`: why nothing is known (`no_request`, `no_capture`, `text_changed`, `nothing_to_check`). Never a no.
- `revision`, `available_at`: a changed outcome is the next revision, available from then. A draw without a row is not read yet.

### `decisions.lesson_candidate_receipts` and the view `decisions.lesson_holds`

`20270101020103`, #718. Whether a lesson that mike kept back came up all the same. Written by the `lesson_receipts` worker (`lesson_receipts/candidates.rs`) from the same window and by the same rule as `lesson_receipts`, without a draw and without an answer by hand.

`lesson_holds` says which lessons were kept back for sure, one row per `item_id` of `decisions.items`. The model answered, the opportunity has one active attempt, and its effect is `held` or `not_yet` without a fault or an override. Nothing says that the lesson got to that agent before the operator's next message: no supply, and no other decision that meant to send it. A lesson that was left out before the question, sent by a fallback or not answered for in time is not in it, nor is one whose revision or request is not known. Everything that learns from holds joins this view on every read, so a delivery that is reported later takes the example back.

- `applicable`: the session ran the command the lesson names or came to its moment (`true`), or the window is whole and the moment came up nowhere (`false`). NULL is never a no; `unsettled` says what is missing.
- `both_ways`: as in `lesson_receipts`. Only where it is true may `applicable` teach.
- `revision`, `available_at`: as in `lesson_receipts`, but only the newest revision is kept.

It never says that a lesson was used or ignored, because the session did not see it. `memory.lesson_selection_evidence.item_id` holds the negative of `item_id` for such a case, and `memory.lesson_fit_sees_excluded` asks about these cases too.

### `decisions.past_lesson_requests` and `decisions.past_lesson_holds`

The receipt worker checks earlier lesson decisions against captured prompts. One row per opportunity records the matching request and the time of the check. A null request means the worker found no unique match. The view links the lessons kept back to those requests and checks their text against the version shown to the chooser. A historical match does not create a live attempt.

### `decisions.attempt_requests`

`20261231236500`, #718. The captured request that a decision attempt was made for, one row per `attempt_id`, written by `llm/decisions/asked_for.rs` when that request is stored. The pipeline shapes a request under a number of the process and reserves its id only when it captures it, and a client asks before it sends its prompt, so `opportunities.request_id` is NULL for `lesson_supply` and `recall_topic`.

- `how` = `request`: mike decided while it shaped this very request.
- `how` = `prompt`: a client had asked about this prompt, and this is the first request of the same session that carried all of its text, on whole lines. Two open questions about the same text belong to no request, nor does a request that repeats an earlier one.
- An attempt without a row is tied to no request. It is never matched by time.

`how` = `tool_result`: a client asked after a tool step and named the tool call the step ended with (`tool_context.tool_use`, Claude Code's own id). The first request of the same session with the result of that call is the one, for a lesson that was sent and for one that was held alike. A later request that sends the history again is never linked, nor is a step whose client does not name the call.

### `decisions.local_answers`

`20261231230400`, #719. What a model on one of the operator's own machines answered to a yes/no question about a decision the turn judge had already made, from the same stored facts. The turn judge writes the answers its verdicts took, the `local_answers` worker the rest, and the decisions page compares them with the judge's ([`DECISION_LABELS.md`](DECISION_LABELS.md#the-model-on-one-question-of-the-turn-judge)).

| Column | Type | Notes |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `record_id` | `BIGINT NOT NULL` | FK → `decisions.records(id)` ON DELETE RESTRICT |
| `question` | `TEXT NOT NULL` | The question as put to the model, with what counts as yes and as no. CHECK not blank |
| `model` | `TEXT NOT NULL` | `local_answers.model` when it was asked. CHECK not blank |
| `yes` | `BOOLEAN NULL` | The answer: `probability` is 0.5 or more |
| `probability` | `DOUBLE PRECISION NULL` | The probability of yes among yes and no. CHECK between 0 and 1 |
| `latency_ms` | `INTEGER NOT NULL` | How long the request took. CHECK `>= 0` |
| `error` | `TEXT NULL` | Why there is no answer: the 4xx status with its body, or the reply without a yes or no |
| `answered_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

UNIQUE `(record_id, question, model)`, which also serves the foreign key. `local_answers_answer_or_error` allows a row either `yes` and `probability` or `error`.

### `decisions.moves`

`20261231230600`, #719 and #716. One row each time a part of a decision point was handed from one answerer to another through `POST /api/decisions/moves`. The setting says who answers now, and `config.change_log` holds every change of it, a change made on the settings page included.

| Column | Type | Notes |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `point`, `part` | `TEXT NOT NULL` | `turn_judge` and `corrected` for the first move. CHECK not blank |
| `from_answerer`, `to_answerer` | `TEXT NOT NULL` | `jev` or the name of a model. CHECK not blank |
| `labels` | `INTEGER NULL` | How many labelled decisions the two were compared on. CHECK above 0 |
| `from_right`, `to_right` | `INTEGER NULL` | How many of them each had right |
| `difference_low`, `difference_high` | `DOUBLE PRECISION NULL` | The 95% interval of the new answerer's share right minus the old one's |
| `source` | `TEXT NOT NULL` | Where the comparison is written up, or why the part moved |
| `moved_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

`moves_figures_together` allows all five figures or none of them.

### `decisions.lesson_readings`

The selector uses this view of current training examples from session notebooks. Only held lessons with an unresolved receipt qualify. A later receipt replaces a reading, and a changed or cancelled note no longer counts. A lesson that names a situation needs a reading of the situation as well as a reading of its relevance.

### `decisions.session_observations`

A session can record a batch of [observations](DECISION_LABELS.md#observations-from-sessions) in `workspace.session_notes.data`. The view returns a row for each valid citation of a closed turn and a decision item. Each row includes the time the reading became available, the digest of the note and the digest of the cited operator message or closing reply. A note may contain other research findings and abstentions. Those stay in the notebook.

The collector resolves conflicting readings and checks existing labels before writing examples. The source `session_observation_v1` has writer `session`. Its rows can train a candidate. They cannot qualify it for use. The notebook owner identifies where the reading was recorded and provides no proof of operator authorship.

### `decisions.learning_examples` and the models fitted on them

`20261231235900`, #718. [`ARCHITECTURE.md`](ARCHITECTURE.md#models-fitted-on-what-happened) says how they work together.

| Table | One row per | Notes |
|---|---|---|
| `learning_sources` | point, axis, source | Which sources count, with their version, writer and role: `fit`, `test_only` or `review`. `whole_point` is false for a source that proves only cases easier or harder than the rest: they train and are reported, and no model goes in force on them. `axis` `*` covers every question of the point |
| `learning_policies` | point, axis | How a question's model is fitted and judged: answers that may never be missed (`critical`) or given wrongly (`never_wrongly`) more often than today's method does, answers a second fit may not lose (`protected`), cost of a mistake per answer, the chance each answer needs before its callers act on it (`cutoffs`; NULL: any), whether its caller compares the answers of one call (`whole_call`), fewest examples per answer, the confidence from which it decides (`min_confidence`; NULL: 0.8), and the number of groups the test period is stretched for. No row: the defaults |
| `learning_reserved_groups` | group | Groups that never train or calibrate, at any point |
| `learning_examples` | piece of evidence, with revisions | `features` (named numbers), `target`, `incumbent` (what mike answered, NULL when it was not asked), `origins` (the rows it came from, with a digest of their text) and `ask_digest`. UPDATE is refused by a trigger. An insert sends `learning_examples` on `proxy.row_changed`, and `trg_learning_examples_erase_earlier_texts` (`20270101020281`) erases the texts of the revisions before it |
| `learning_texts` | example | `ask`: state and questions for a replay. A loan: NULL once erased, with `erased_at` and `erased_why` (`replaced` and `withdrawn` by the trigger on `learning_examples`, `expired` by the next write of examples) |
| `learning_replays` | example, answerer | What today's model said on a test case it was never asked about. `answer` is what the caller would have made of it, `answers` every answer of that call. For the comparison only |
| `learning_artifacts` | fitted model | `model` as JSON, with the SHA-256 of what mike wrote as `digest` |
| `learning_runs` | fit, or attempt without enough examples | The example ids of each part, windows, counts, policy, figures (`metrics`, with `calibration` and `benchmarks`; a figure that could not be taken has `measured` false and `why`), `decision` (`activated`, `kept`, `insufficient`) and the reason |
| `learning_activations` | change of the model in force | The newest row of a point, variant and axis counts. `artifact_id` NULL: none. An insert notifies `mike.config_changed` |
| `learning_loads` | machine, point, variant, axis | What that machine made of the model in force: `loaded`, `corrupt`, `too_new`, or `stopped` when nothing is in force any more |

`learning_example_stands(id)` says whether an example's session and origins are all still there, unchanged and not excluded; `learning_origin_now(kind, id)`, `learning_session_stands`, `learning_turn_stands` and `learning_judged_turn_stands` are its parts (`20270101013000`). Storing and withdrawing examples check many origins at once: `learning/sql/origins_now.sql` reads them in one statement by the same rules, and `standing_db_tests.rs` fails when the two disagree.

`learning_example_stands`, `learning_call` and `is_typed_by_the_operator` carry `SET plan_cache_mode = 'auto'` (`20270101020280`). mike's connections set `force_custom_plan`, under which Postgres plans the body of an SQL function again on every call, and these three are called once per row. `CREATE OR REPLACE FUNCTION` drops the setting, so a migration that replaces one of them sets it again; `standing_db_tests.rs` fails when it is missing.

**`decisions.judged_turns_v`** (`20270101013100`, #719) holds the turns that may teach the turn judge: closed, opened by a person or by the program that runs the session, not by an agent, in a session of a kind that counts, and not left out. `learning_judged_turn_stands(id)` asks it, so a turn that is reclassified or left out later stops teaching.

**`decisions.lesson_comparison_scope`** (`20270101014460`, #718) has one row for each receipt example of `lesson_selection_v1` that counts now. `reason` is NULL when a comparison of readers may use the example, and otherwise names the first check it fails: its session, turn, prompt, lesson, supply or receipt. The dedicated lesson selector learns from all of them. Conflicting labels, reserved groups and the times of a run are left to whoever reads the view.

Views: `learning_evidence` (the examples that count now; `known_at` is when the target could first be used) and `learning_in_force`. Functions: `learning_axis(question_key)`, which takes the numbers out of a question key, and `learning_group(session_id)`, the oldest ancestor of a session. Runs, activations and loads refer to an artifact together with its point, variant and axis, so a model can't be put in force at another question.

### The decisions themselves: `decisions.opportunities` and the tables under it

`20261231235700_decision_opportunities.sql`, #718. `decisions.records` has a row per call to a model. These tables have a row for every decision that was due, asked or not, and one row per item where a call asked about several. `Decider` writes them behind the answer (`crates/mike-base/src/llm/decisions/trace/`), so nothing waits for them.

| Table | One row per | What it says |
|---|---|---|
| `opportunities` | Decision that was due. `id` is made from the point, the question set, the subject and the facts, so asking again about the same facts finds the same row | `eligibility`: `eligible`, `policy_skip`, `settled_by_rule`, `no_candidates` or `evidence_missing`, with `reason` for all but the first; `mode`, `on` as soon as the point was on when it was asked about these facts, else `shadow`; the subject ids of `decisions.records`; `subject_key` and `group_key`; `known_until`, the latest moment a fact in it may come from; `client` and `role`, the session's kind at that time |
| `items` | Question about one thing, UNIQUE `(opportunity_id, question_key)` | `axis` (the question key with `*` for digits), `item_key` (the thing judged, such as `turn:55` or `turn:55/lesson:12`), the options on offer, and `left_out_by` for a candidate a filter dropped before the question. Its own `session_id`, turn, request and group when a call asks about things of several sessions |
| `snapshots` | Opportunity | `state_hash`; `features`, the numbers a fitted model reads for each question, which no prompt and no row of `decisions.records` holds: what the caller gave under `state._learning`, else what `learning::features_of` reads from the facts of a live decision, with `feature_version` `read_from_the_facts_1`. A decision that a rule settled, or that was filled in from an old record, has only what the caller gave; the sources; what was missing or cut. `state` and `questions` only when no record holds them, as when a rule or a fitted model answered alone, and never for a decision skipped by policy. `text_withdrawn_at` says when `state`, `questions` and `features` were emptied |
| `attempts` | Time an answer was sought | `role` (`active`, or `comparison` for a point in shadow), `origin` (`fresh`, `reused`, `kept`, `rule`), `outcome` (`answered`, `partly_answered`, `timeout`, `http_error`, `transport_error`, `schema_error`, `refused`, `breaker_open`, `cancelled`), `record_id`, and `answerer_revision`: the model, its corrections and the fitted models in force. Where a rule of the caller answers unless a fitted model decides (`trace::by_default`), it is `rule/default@<version>` with the fitted models in force, for both. `timing` has the microseconds measured for such an answer: `lookup_us`, `fallback_us` (the rule), `elapsed_us`, `decided` and `remaining`. No model was called, so there is no `record_id`, and no `deadline_ms` because these callers have none |
| `attempt_answers` | Attempt, item and method | The answer in the words of `learning_examples.target`, its probability, and `decides` on the one the caller received, at most one per item. `set_aside_by` says why a fitted model's answer did not decide: `not_sure_enough`, `caller_cut_off` or `call_not_whole` |
| `effects` | Attempt, item, consumer and destination | What the caller did (`action`), the value it acted on, `overridden_by`, the `chance` it was drawn with, and `status`. `intended` is the caller's word. `delivered` needs a `receipt`, the row that proves it, or, where nothing is stored, the word of the program that used it. `no_action` stays: a receipt for the same place never turns it into `delivered` |
| `passed_over` | Day, machine, point and reason | How often a caller had a case and did not ask, where a row per case would be too many. `point_off` and `layer_off`: a caller wanted the point while it, or all decisions, were switched off |
| `capture_gaps` | Loss | Rows of these tables that did not reach the database, and why |

`effects` and `attempt_answers` carry the `opportunity_id` of their attempt in both foreign keys, so neither can name an item of another decision. An `effects` row without `item_id` says what was done with a call as a whole and counts for none of its items.

An answer is used again (`Decider::reuse`) only when it was in force, for the same facts and questions, under the same `answerer_revision`. The attempt that reads it belongs to the decision the answer came from when the subject is the same, also when it was read without the numbers. `Decider::beside(point)` reads another point's answers the same way, and gives nothing while that point is off or in another mode.

`memory.supplied_items.decision_attempt` (`20261231235800`) names the attempt that sent a lesson. A sent lesson counts as delivered only when a supply names its attempt with the same chance.

### `decisions.evidence`

`20261231235750_decision_evidence.sql`, #718. One observation about one item on one axis, UNIQUE `(point, axis, item_key, source, source_key, source_version, observation)`. Rows are added and never changed (`trg_evidence_as_written`). `state` is `settled` (`value` is the answer), `excluded` (`value` was a wrong answer), `unknown` or `censored`; the last two are never a no. `assisted` says that the writer saw a model's answer first, `partial` that the source sees only part of the question.

`decisions.observe(jsonb)` writes an array of observations and returns how many rows it added. The same ones again add nothing. A changed one, or one with `withdrawn`, becomes the next observation of its event with `supersedes_id`, and its `available_at` is the moment it was written; `stated_at` keeps what the source gave. Writers of one source take turns.

The view `decisions.resolved_evidence` gives the settled value of each item: the operator before git, sessions and code, without assisted, withdrawn or model-written observations. Where equally strong sources disagree, `conflicting` is true and `value` is NULL. Which sources may fit a model is said by `decisions.learning_sources`.

**Whose text a decision holds** (`20270101012950`, #719; `20270101013200`, #718). A decision about one turn also shows words of the turns around it: the request and answer before a short request, the last answer before a late reply, and the message itself. `decisions.snapshots.sources` names each of them as `{"kind": "turn", "id"}`. `decisions.turns_read_v` lists per decision every session and turn whose text it may hold: its subject, the turn of its message, its items and the turns named in `sources`. A decision that names no turn gets every left-out turn of its session as well, because nobody knows which ones it read. `decisions.made_from_left_out(uuid[])` says which of the given decisions hold text of a turn that is left out or has been gone for a day: by that view, and by any session, request, tool use, lesson, mail, skill draft or work thread named in `sources` or in an item key (a supplied item stands for its lesson or thread). A session named in `sources` stands for all of its text, so any left-out turn of it counts; one in an item key only says what the decision is about. A `skill_draft` counts by the lessons it was written from. A thread counts when anything of a session that wrote to it is left out, also a single turn, because its entries do not say which turn they come from. `decisions.holds_left_out_text(opportunity)` asks it about one decision. A caller that puts text of another session into its facts has to name it in `Trace.sources`; otherwise it cannot be followed.

**What a replay may read** (`20270101013400`, #718). `mike decisions replay` builds its question again from the turns around the one it is about, so its rule is stricter than `decisions.learning_session_stands`. `decisions.replay_may_read_session(session)`: the session is there and `eval.population_exclusions` leaves out neither it nor any of its turns. `mike decisions export` and `mike eval run` ask the same functions. `decisions.replay_sessions_of(records)`: every session that stored decisions have text from, as `(record_id, session_id)`, through its session, turn, request, mail or note, and the turns in `decisions.turns_read_v`; a NULL row stands for one that is gone or not known. `decisions.replay_may_count_records(records)`: those of the given decisions whose sessions may all be read, whose text was not withdrawn, and which took nothing else from a session that is left out, such as a lesson or a mail (`decisions.made_from_left_out`). That is asked at once and does not wait for the hourly pass that empties texts; `decisions.replay_may_read_record(record)` asks it for one. A decision that names no session may not be read. The migration also takes `mode = 'replay'` records out of `decisions.labels`: `import-replay` stores no session with them, so no rate may rest on them.

**Whose words a stored decision holds.** That rule is enough for answers and numbers. For text, `decisions.replay_may_read_records` also asks `decisions.knows_whose_text(records)`. A decision says whose words it holds in one of three ways. `decisions.its_text_is_from(point)` is `its_own_session` when the point is only ever given words of the session it names, or `its_items` when there is one question for each lesson, card, turn or session it was shown; every one of those must still be there. Any other point must list its sources, which only decisions made since the sources are noted do. A decision that does none of the three gives no text to a replay or an export with text. `decisions.why_text_is_held(record)` is the same for the Decisions page: `withdrawn`, `left_out`, or `sources_not_known` for a decision from before the sources were noted. The page then gets no facts, no wording of the questions, no error text and no notes of a label (`text_held` says why); answers, times and results stay.

**Text on loan** (`20270101013200`, #718). mike's copies of a turn do not keep its text once the turn is left out (`eval.is_excluded`) or has been gone for a day. `decisions.withdraw_texts()` then empties `state`, `questions` and `features` of `decisions.snapshots`, and `state`, `request_body`, `response_raw`, `facts` and the wording of `questions` of `decisions.records`, and sets `text_withdrawn_at` on both, for every decision that `decisions.made_from_left_out` finds. The hash of the facts, the answers, what was done and every other table stay. The hourly `decision_labels` pass runs it before anything is learned from or sent to another model, and does neither when it fails. A new decision is checked in the transaction that writes its attempt. Only records written since then are on loan (`text_on_loan`); older ones are never emptied. `decisions.local_answers` holds one fixed question and no text of a turn. Not covered: `composed` and `decisions.items.item_key`, which can hold a topic or thread name.

The view `decisions.decided_items` has one row per item of every decision: the facts, the answer in force, what was done with it and whether that arrived. `decisions.capture_backfills` says how far the filling of these tables from older rows of `decisions.records` has come.

### `decisions.blind_checks`

Decisions the operator judges without seeing what mike answered ([`DECISION_LABELS.md`](DECISION_LABELS.md#blind-checks)). One row per drawn `item_id` (`decisions.items`, unique).

| Column | Meaning |
|---|---|
| `key` | Random UUID, the address of its page |
| `session_id` | The one session whose prompts can answer it. No FK, as elsewhere in `decisions` |
| `offered` | The words that count as an answer and the value each stands for: `[{"answer": "yes", "value": "true"}, …]` |
| `stratum`, `chance`, `is_uniform` | `uncertain`, `confident` or `settled` (code had settled the decision, which says nothing about this question); the probability of the draw; true for a random draw from the half of all items that only random draws may take, false for a hard case that was picked |
| `drawn_at`, `opened_at` | When it was drawn, and when the page first showed the facts |
| `said_at`, `answered_at`, `answer`, `proof` | When the reply was typed, when mike stored it, its value, and `check:<id>/turn:<id>`. All set or all `NULL` |

`trg_blind_check_as_drawn` refuses a change to what was drawn, opened or answered.

| Function | Says |
|---|---|
| `decisions.is_a_reviewers_session(session)` | whether prompts of this session can answer a check |
| `decisions.blind_replies(check)` | every prompt of the session that names the check, with `refused_because`, `NULL` for a proven answer |
| `decisions.blind_state(check)` | `waiting`, `ready`, `stored`, `unknown`, `taken_back` or `closed`, and why |
| `decisions.blind_proof_stands(proof)` | whether the answer is still proven. Never `NULL` |
| `decisions.blind_source(is_uniform)` | the source of the answer: `blind_check` or `blind_check_hard` |

The view `decisions.blind_observations` gives each answered check as an observation, withdrawn when its proof doesn't stand.

### `decisions.answers_shown`

One row per `item_id` whose answer the Decisions page has shown, with `shown_at`.

The view `decisions.visible_answers` (`20270101014120`) combines these rows with `projects.pairs_shown`.
A blind draw leaves out every item whose `point`, `axis` and `item_key` match a disclosure by the time of
the draw. A pair shown on the projects page has a `NULL` axis, so the disclosure covers every question
about that pair at `project_merge`. When a reply arrives, `decisions.answer_was_shown(item, until)` checks
the same view again through the time of the reply.

### `decisions.loop_runs`

One row per `decisions_loop` run. The loop reads the newest `finished_at` to know whether a run is overdue.

| Column | Type | Notes |
|---|---|---|
| `id` | `BIGSERIAL PRIMARY KEY` | |
| `started_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `finished_at` | `TIMESTAMPTZ NULL` | NULL while the run is going |
| `machine_uuid` | `UUID NULL` | |
| `report` | `JSONB NOT NULL DEFAULT '{}'` | Per-point counts, AUROC, the share of applied decisions that were right with its Wilson lower bound, labels per day, labels still short of 30, findings |

#### `decisions.model_runs`

Added by `20270101020330_decision_model_runs.sql`. One row for each training of mike's own decision model: `name` (what `local_answers.model` is set to when it goes live), `went` (`live`, `kept`: the one in use stayed, or `failed` with `why`), `examples` (how many of each kind), `scores` (right, cases and always giving the commonest answer, for the model in use and the new one, on outcomes and on labelled cases) and `questions`, the same per question. Written by `mike decisions model-run`; never pruned.

### Changes the same migration makes elsewhere

`steering.evaluations`: `evaluations_arm_check` becomes `CHECK (arm IS NULL OR arm IN ('treated', 'holdback', 'precheck_held'))`, where `precheck_held` marks a fire that was held and never delivered; only history rows carry an `arm`. `evaluations_auto_label_shadow_only` becomes `CHECK (label_source IS NULL OR label_source NOT IN ('next_message', 'session_end') OR mode = 'shadow' OR COALESCE(arm, '') IN ('holdback', 'precheck_held') OR intervention_uuid IS NULL)`.

`wright.checks`: the migration seeds `decisions_health` (source `capture_db`, daily, params `max_failure_share` 0.2 and `window_hours` 24; later migrations add `min_silent_calls` 20 and `fleet_points`, the points whose silence is judged only while fleets work; `20261231231000` drops the spend ceiling and the missing key, which mike's own model does not have).

The fleet layer's migration `20261114190000_fleet_decisions.sql` adds `mailbox.messages.held_until_turn`, `launch.tree_checks.triage` and `launch.request_efforts`, documented under their own tables.

---

## Domain: `steering`

Tracks steerer definitions, steerer evaluations and the notes that came of them.

### `steering.authorities` (vocab)

Seeded: `supply_context` (1), `redirect` (2), `command` (3).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Authority code |
| `description` | `TEXT NOT NULL` | Human-readable description for UI display |

---

### `steering.modes` (vocab)

Seeded: `augment` (1), `drive` (2).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Mode code |
| `description` | `TEXT NOT NULL` | Human-readable description for UI display |

---

### `steering.verdicts` (vocab)

Seeded: `fired` (1), `suppressed_debounce` (2), `suppressed_arbitration` (3), `no_drift` (4), `gate_miss` (5), `failed_closed` (6).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | Verdict code |
| `description` | `TEXT NOT NULL` | Human-readable description for UI display |

---

### `steering.steerers`

One row per steerer definition. Steerers are intervention agents that can be enabled/disabled and deleted.

Every insert, delete and changing update publishes `proxy.row_changed` (table `steerers`, `20261120167100`).

`20261231212602_remove_verifier_and_turn_guard.sql`:

- deletes the `verifier` and `turn_guard` steerers that nothing refers to, and marks the others deleted
  (`enabled = false`, `deleted_at` set) so their evaluations, interventions, thresholds and promotions stay;
- deletes the `steering.question_policies` rows with no promotion, the `turn_guard` toggle and 33 settings,
  from `config.settings` and `config.machine_settings`;
- clears the open alarms of the kinds `steer_question_eligible`, `steer_holdback_harm` and
  `steer_wrong_wake_ceiling`, and the open `steer_question_demoted` ones that name no steerer;
- drops two views, eight indexes of `steering.evaluations` and two of `steering.interventions`, and changes three
  Wright checks (see [`wright.checks`](#wrightchecks)).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | Stable surrogate |
| `name` | `TEXT NOT NULL UNIQUE` | Internal steerer identifier |
| `display_name` | `TEXT NOT NULL` | Human-readable label, distinct from `name` |
| `description` | `TEXT NOT NULL` | Operator-facing description of what the steerer does |
| `agent_id` | `BIGINT NOT NULL` | FK → `agents.agents(id)` ON DELETE RESTRICT; agent persona used for the tier-2 agent-composition prompt fallback (`resolve_verdict_system_prompt`) |
| `authority_id` | `BIGINT NOT NULL` | FK → `steering.authorities(id)` ON DELETE RESTRICT |
| `default_mode_id` | `BIGINT NOT NULL` | FK → `steering.modes(id)` ON DELETE RESTRICT |
| `model` | `TEXT NOT NULL` | OpenRouter model id used for this steerer's judge call; empty string inherits the configured `steerer.model` fleet default (`SettingApplies::OnRestart` — a changed default takes effect on the next restart) (issue temet-ai/mike-private#125) |
| `priority` | `INTEGER NOT NULL` | Ordering/tie-break among steerers (`steerers_priority_nonneg` CHECK, `>= 0`) |
| `enabled` | `BOOLEAN NOT NULL DEFAULT FALSE` | User-facing disable toggle; does not delete the row |
| `config` | `JSONB NOT NULL DEFAULT '{}'` | Per-steerer tunables (e.g. `debounce_turns`, `confidence_threshold`, `class`, `requires`) |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `prompt` | `TEXT NULL` | Operator-authored system prompt (tier 1 of `resolve_verdict_system_prompt`); non-NULL/non-empty wins over the agent-composition lookup and the static default |
| `deleted_at` | `TIMESTAMPTZ NULL` | Terminal soft-delete marker; NULL = live, non-NULL = deleted |
| `kind` | `TEXT NOT NULL DEFAULT 'refocus'` | Steerer discriminator; `refocus` \| `memory_keeper`, plus `verifier` and `turn_guard`, which only deleted rows kept as history carry (`steerers_kind_check` CHECK) |
| `auto_enrol` | `BOOLEAN NOT NULL DEFAULT FALSE` | `TRUE` auto-enrols every new session at session start |
| `trigger_point` | `TEXT NOT NULL DEFAULT 'response'` | Which event type fires this steerer; `user_prompt` \| `response` \| `turn_end` (`steerers_trigger_point_check` CHECK) |
| `invocation` | `TEXT NOT NULL DEFAULT 'every_turn'` | `every_turn` judges every matched event; `pattern` judges only when `pattern` keywords match (`steerers_invocation_check` CHECK) |
| `pattern` | `TEXT NULL` | Newline-separated keyword/regex list gating evaluation when `invocation='pattern'`; NULL when `invocation='every_turn'` |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE; NULL = global (fires/enrols across every project); set = confines auto-enrolment to that project's sessions |

**Indexes:**
- `idx_steerers_agent_id`: `agent_id` (BTree)
- `idx_steerers_authority`: `authority_id` (BTree)
- `idx_steerers_mode`: `default_mode_id` (BTree)
- `idx_steerers_enabled`: `id WHERE enabled = TRUE` (BTree partial)
- `idx_steerers_auto_enrol_active`: `(id, default_mode_id, authority_id) WHERE auto_enrol = TRUE AND enabled = TRUE AND deleted_at IS NULL` (BTree partial) — session-start auto-enrol scan
- `idx_steerers_project_id`: `project_id WHERE NOT NULL` (BTree partial)

**Purpose of `deleted_at` vs `enabled`:** `enabled = false` is a reversible disable; `deleted_at IS NOT NULL`
is a terminal delete. A deleted steerer is dropped from the roster (list_steerers filters `deleted_at IS NULL`)
while its row and all intervention attribution history are retained — `interventions.steerer_id` is
`ON DELETE RESTRICT`, so the row must survive.

**Efficiency delivery metadata.** The existing `config` column also holds `class` and `requires`
(binary/tool availability checks). Migration `20260928070000_efficiency_steerer_class.sql` sets
`class: "efficiency"` on five named, non-deleted steerers when that key is absent. It sets `requires`
only for `ast-grep-over-grep`, recording `ast-grep`, `sg` and LSP availability checks. Existing
operator-supplied keys are preserved. The steerer registry and API retain the complete configuration.

---

### `steering.enrolments`

One row per `(session, steerer)` enrolment — which steerers are active for a session, in what mode, with what
authority. Auto-enrolled at session start for steerers with `auto_enrol = TRUE`, or explicitly via the
enrol/disenrol endpoints. `disenrolled_at IS NULL` = currently active.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `steerer_id` | `BIGINT NOT NULL` | FK → `steering.steerers(id)` ON DELETE CASCADE |
| `mode_id` | `BIGINT NOT NULL` | FK → `steering.modes(id)` ON DELETE RESTRICT |
| `authority_id` | `BIGINT NOT NULL` | FK → `steering.authorities(id)` ON DELETE RESTRICT |
| `enrolled_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `enrolled_by` | `TEXT NOT NULL` | Origin of the enrolment (e.g. `auto` for session-start auto-enrol, else an operator/session identifier) |
| `disenrolled_at` | `TIMESTAMPTZ NULL` | NULL = active enrolment |

**Constraints:**
- `uq_enrolment_session_steerer`: UNIQUE `(session_id, steerer_id)`

**Indexes:**
- `idx_enrolments_session_id`: `session_id` (BTree)
- `idx_enrolments_steerer_id`: `steerer_id` (BTree)
- `idx_enrolments_mode`: `mode_id` (BTree)
- `idx_enrolments_authority`: `authority_id` (BTree)
- `idx_enrolments_active`: `session_id WHERE disenrolled_at IS NULL` (BTree partial) — hot path: which steerers is this live session enrolled in, right now

---

### `steering.interventions`

One row per steerer evaluation (fired or not). A fired intervention links to both the captured request and
the captured response. Written best-effort from `fleet.rs` after evaluation completes.

**Two-stage delivery protocol:**
- `sent_request_id`: records which `requests.requests` row carried the intervention nudge as an injected
  `<system-reminder>`. NULL = nudge not yet sent (queued but not yet injected into a captured request, or
  fires that predate the migration).
- `delivered_request_id`: records confirmed delivery — set after the upstream returns 2xx, proving Anthropic
  accepted the request carrying the nudge. NULL = sent but not yet confirmed, or never sent.
- `processed_at`: timestamp of confirmed delivery (set alongside `delivered_request_id`).

`delivery_channel` says how a note reaches the session: `append` is queued for the session's next
request; NULL is delivered when the steerer fires; `wake` is on history rows only.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid() UNIQUE` | Stable surrogate |
| `steerer_id` | `BIGINT NOT NULL` | FK → `steering.steerers(id)` ON DELETE RESTRICT |
| `enrolment_id` | `BIGINT NULL` | FK → `steering.enrolments(id)` ON DELETE CASCADE; NULL on older fires made without an enrolment |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `verdict_id` | `BIGINT NOT NULL` | FK → `steering.verdicts(id)` ON DELETE RESTRICT; outcome of the evaluation (`fired`, `suppressed_debounce`, `no_drift`, …) |
| `mode_id` | `BIGINT NOT NULL` | FK → `steering.modes(id)` ON DELETE RESTRICT; steerer's mode at fire time |
| `authority_id` | `BIGINT NOT NULL` | FK → `steering.authorities(id)` ON DELETE RESTRICT; steerer's authority at fire time |
| `trigger_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request that triggered the evaluation |
| `gate_reason` | `TEXT NULL` | Why the config-driven gate suppressed or allowed evaluation |
| `off_thread_topic` | `TEXT NULL` | History: the question or rule behind a note of the removed turn guard, and on older rows what the session drifted into. New rows leave it NULL |
| `confidence` | `DOUBLE PRECISION NULL` | Judge model's confidence in the verdict, 0.0–1.0 (`interventions_confidence_range` CHECK) |
| `verdict_json` | `JSONB NULL` | Raw judge verdict payload verbatim |
| `model` | `TEXT NULL` | OpenRouter model id used for this evaluation's judge call |
| `anchor_text` | `TEXT NULL` | Text anchor the intervention quotes or targets |
| `payload_text` | `TEXT NULL` | Nudge text sent to the session; required when `verdict_id` = `fired` (`interventions_fired_has_payload` CHECK) |
| `sent_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; request carrying the nudge (attempt) |
| `sent_response_id` | `BIGINT NULL` | FK → `responses.responses(id)` ON DELETE SET NULL; response to the delivered intervention request |
| `operator_turn_id` | `BIGINT NULL` | FK → `memory.operator_turns(id)` ON DELETE SET NULL; the operator turn a fired intervention is attributed to |
| `sent_at` | `TIMESTAMPTZ NULL` | When the nudge was sent (attempt); paired with `sent_request_id` |
| `processed_at` | `TIMESTAMPTZ NULL` | Timestamp of confirmed delivery; set alongside `delivered_request_id` |
| `expires_at` | `TIMESTAMPTZ NULL` | When a pending (sent but unprocessed) intervention becomes stale; backs `idx_interventions_pending` |
| `reverted_at` | `TIMESTAMPTZ NULL` | When the intervention was reverted |
| `revert_reason` | `TEXT NULL` | Why the intervention was reverted |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `missing_evidence` | `TEXT NULL` | History: the unbacked claim behind a fire of the removed `verifier` steerer. New rows leave it NULL |
| `fired_response_id` | `BIGINT NULL` | FK → `responses.responses(id)` ON DELETE SET NULL; the assistant response evaluated by the steerer (response to `trigger_request_id`), distinct from `sent_response_id` |
| `delivered_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; request confirming delivery (confirmed) |
| `pushed_at`, `acked_at` | `TIMESTAMPTZ NULL` | When the note was pushed to the session, and when that push was acknowledged |
| `bundle_id` | `BIGINT NULL` | The judge configuration behind the fire |
| `delivery_channel` | `TEXT NULL` | `append`, NULL, or `wake` on history rows; see above |
| `addressed_to` | `TEXT NULL` | `session`, or `parent_for_actor` for a note about a sub-agent sent to its parent session |
| `deliver_after`, `wake_state`, `wake_claimed_at`, `wake_resolved_at` | `TIMESTAMPTZ`, `TEXT`, `TIMESTAMPTZ`, `TIMESTAMPTZ`, all NULL | History: the deferred push of a wake. Nothing writes them |
| `wake_attempts` | `SMALLINT NOT NULL` | History, as above |

**Indexes:**
- `idx_interventions_steerer_id`: `steerer_id` (BTree)
- `idx_interventions_enrolment_id`: `enrolment_id` (BTree)
- `idx_interventions_session_created`: `(session_id, created_at DESC)` (BTree)
- `idx_interventions_verdict`: `verdict_id` (BTree)
- `idx_interventions_mode`: `mode_id` (BTree)
- `idx_interventions_authority`: `authority_id` (BTree)
- `idx_interventions_trigger_request_id`: `trigger_request_id WHERE NOT NULL` (BTree partial)
- `idx_interventions_sent_request_id`: `sent_request_id WHERE NOT NULL` (BTree partial)
- `idx_interventions_sent_response_id`: `sent_response_id WHERE NOT NULL` (BTree partial)
- `idx_interventions_operator_turn_id`: `operator_turn_id WHERE NOT NULL` (BTree partial)
- `idx_interventions_pending`: `(session_id, expires_at) WHERE sent_at IS NOT NULL AND processed_at IS NULL` (BTree partial) — staleness sweep
- `idx_interventions_delivered_request_id`: `delivered_request_id WHERE NOT NULL` (BTree partial)
- `idx_interventions_fired_response_id`: `fired_response_id WHERE NOT NULL` (BTree partial)
- `brin_interventions_created_at`: `created_at` BRIN(32) — time-range scans

---

### `steering.evaluations`

Every evaluation of a steerer past its invocation gate, on every path (user prompt, response, turn end, turn
closed, quiescence), live or shadow. A row starts `dispatched` and becomes `resolved_pass` or
`resolved_correction` with its verdict or the reason nothing was judged. `steering.interventions` records live
fires only, so a pass is written nowhere else. Added in `20260805400001_steering_evaluations.sql`
([issue #117](https://github.com/temet-ai/mike-private/issues/117)) and generalised to all steerers in
`20260924220000_steering_evaluations_generalise.sql`.

A `dispatched` row whose evaluation never finished stays as it is. A retry of the same session input takes the
row over instead of adding one.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `uuid` | `UUID NOT NULL DEFAULT gen_random_uuid() UNIQUE` | Stable surrogate, returned to the caller for `resolve_evaluation` |
| `steerer_id` | `BIGINT NOT NULL` | FK → `steering.steerers(id)` ON DELETE RESTRICT |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `operator_turn_id` | `BIGINT NOT NULL` | FK → `memory.operator_turns(id)` ON DELETE CASCADE; the turn being evaluated |
| `status` | `TEXT NOT NULL` | `dispatched` \| `resolved_pass` \| `resolved_correction` (CHECK constraint) |
| `intervention_uuid` | `UUID NULL` | FK → `steering.interventions(uuid)` ON DELETE SET NULL; set only for a live `resolved_correction` |
| `dispatched_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `resolved_at` | `TIMESTAMPTZ NULL` | |
| `verdict_json` | `JSONB NULL` | The whole verdict, or why nothing was judged. NULL until resolved, and when `steerer.retain_pass_verdicts` is off |
| `confidence` | `DOUBLE PRECISION NULL` | The model's confidence in its verdict, 0 to 1 |
| `reason` | `TEXT NULL` | The model's own reason |
| `bundle_id` | `BIGINT NULL` | The judge configuration; no FK |
| `mode` | `TEXT NOT NULL DEFAULT 'live'` | `live` \| `shadow`; a shadow would-fire is `resolved_correction` with no intervention |
| `trigger_point` | `TEXT NULL` | `user_prompt` \| `response` \| `turn_end` \| `turn_closed` \| `quiescence` |
| `trigger_request_id` | `BIGINT NULL` | The request that triggered the evaluation; no FK |
| `session_input_id` | `BIGINT NULL` | FK → `state.session_inputs(id)` ON DELETE SET NULL; the queued input it answers |
| `outcome_label` | `TEXT NULL` | `right` \| `wrong` \| `indeterminate` |
| `label_source` | `TEXT NULL` | `operator`, `session_reply` (needs an intervention) or `replay`; `next_message` and `session_end` are history |
| `labelled_at`, `label_evidence` | `TIMESTAMPTZ NULL`, `JSONB NULL` | The four label columns are all set or all NULL, and need a resolved row |
| `question`, `arm`, `holdback_draw`, `arm_anchor_turn_id`, `due_at`, `reach_at_due` | NULL | History: set only on rows of the removed turn guard |

**Indexes:**
- `idx_evaluations_steerer_id`: `steerer_id` (BTree)
- `idx_evaluations_operator_turn_id`: `operator_turn_id` (BTree)
- `idx_evaluations_session_dispatched`: `(session_id, dispatched_at DESC)` (BTree) — the newest evaluations of a session
- `idx_evaluations_steerer_question_dispatched`: `(steerer_id, question, dispatched_at DESC)` (BTree)
- `idx_evaluations_intervention_uuid`: `intervention_uuid WHERE NOT NULL` (BTree partial)
- `idx_evaluations_reply_label_queue`: `dispatched_at WHERE intervention_uuid IS NOT NULL AND outcome_label IS NULL` (BTree partial)
- `evaluation_input_question`: UNIQUE `(session_input_id, question) NULLS NOT DISTINCT WHERE session_input_id IS NOT NULL` — one row per input

Read through `GET /api/sessions/{id}/evaluations` and `GET /api/steering/evaluations/stats`.

### `steering.question_policies`

History: nothing reads or writes this table, and it holds only the policies that a row of `steering.question_promotions` refers to. Added in migration `20260925000600_turn_guard.sql` (JC16): one mode per (steerer, question) of the removed turn guard. UNIQUE `(steerer_id, question)`; CHECK `question_policies_handback_never_wakes`. `20260925000700_steer_question_promotion.sql` added `holdback_pct` and `holdback_salt` and widened `updated_via` with `api` and `auto`.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `steerer_id` | bigint NOT NULL REFERENCES steering.steerers(id) ON DELETE CASCADE |
| `question` | text NOT NULL CHECK (question IN ('relapse', 'unbacked_wait', 'authorised_handback', 'unobserved_done')) |
| `mode` | text NOT NULL DEFAULT 'shadow' CHECK (mode IN ('off', 'shadow', 'append', 'wake')) |
| `updated_at` | timestamptz NOT NULL DEFAULT now() |
| `updated_via` | text NOT NULL DEFAULT 'migration' CHECK (updated_via IN ('migration', 'spa', 'cli', 'api', 'auto')) |
| `holdback_pct` | smallint |
| `holdback_salt` | uuid |

### `steering.question_promotions`

History: nothing reads or writes this table. Added in migration `20260925000700_steer_question_promotion.sql` (JC17): every change of a question of the removed turn guard to or from `append` or `wake`, with the gate evidence in `gate_json`, the `override_reason` of a promotion against a failing gate, the steerer it replaced or restored, and `change_log_id` (no FK). The same migration added the arm columns of `steering.evaluations` and the wake columns of `steering.interventions`.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `policy_id` | bigint NOT NULL REFERENCES steering.question_policies(id) ON DELETE CASCADE |
| `from_mode` | text NOT NULL CHECK (from_mode IN ('off', 'shadow', 'append', 'wake')) |
| `to_mode` | text NOT NULL CHECK (to_mode IN ('off', 'shadow', 'append', 'wake')) |
| `action` | text NOT NULL CHECK (action IN ('promote', 'demote', 'auto_demote')) |
| `decided_via` | text NOT NULL CHECK (decided_via IN ('spa', 'api', 'cli', 'auto')) |
| `decided_at` | timestamptz NOT NULL DEFAULT now() |
| `gate_passed` | boolean NOT NULL |
| `gate_json` | jsonb NOT NULL |
| `override_reason` | text |
| `replaces_steerer_id` | bigint REFERENCES steering.steerers(id) ON DELETE SET NULL |
| `restored_steerer_id` | bigint REFERENCES steering.steerers(id) ON DELETE SET NULL |
| `change_log_id` | bigint |

### `steering.guard_thresholds`

Every insert, update and delete publishes `proxy.row_changed` (table `guard_thresholds`, `20261120166400`); the cross-session worker re-reads the thresholds in force only after it, since rows change only when a threshold pass writes them.

Added in migration `20260925000800_guard_thresholds.sql` (JC18). Append-only history of calibrated confidence thresholds. The threshold pass writes one row per `eval.rollups` generation for monitor-over-sleep, with `question` `fire`, `scope` `global`, `label_basis` `weighted_by_source` and `question_mode` `append`: the labelled count, the bar, floor, ceiling and static threshold, the candidate, the threshold in force after the row, the `decision` (`applied`, `shadow_only`, `held_hysteresis`, `held_cooldown`, `below_bar`, `insufficient`, `mode_off`) and every bin used in `detail`. The threshold in force is the steerer's latest `applied` row. Rows with another `question`, and the decision `held_wake_floor`, are history of the removed turn guard. `20260925000801_change_log_calibration.sql` widens `config.change_log` with `guard_threshold` and `directive_decision` subjects and the `calibration` via.

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `steerer_id` | bigint NOT NULL |
| `question` | text NOT NULL CHECK (question IN ('relapse', 'unbacked_wait', 'authorised_handback', 'unobserved_done', 'fire')) |
| `scope` | text NOT NULL CHECK (scope IN ('project', 'global')) |
| `project_id` | bigint |
| `computed_at` | timestamptz NOT NULL DEFAULT now() |
| `rollup_id` | bigint NOT NULL |
| `rollup_finished_at` | timestamptz NOT NULL |
| `window_start` | timestamptz NOT NULL |
| `window_end` | timestamptz NOT NULL |
| `label_basis` | text NOT NULL CHECK (label_basis IN ('auto_shadow_gold_relayed', 'holdback_gold_relayed', 'weighted_by_source')) |
| `question_mode` | text NOT NULL CHECK (question_mode IN ('off', 'shadow', 'append', 'wake')) |
| `threshold_mode` | text NOT NULL CHECK (threshold_mode IN ('off', 'shadow', 'apply')) |
| `n_labelled` | integer NOT NULL CHECK (n_labelled >= 0) |
| `precision_bar` | double precision NOT NULL CHECK (precision_bar > 0 AND precision_bar <= 1) |
| `threshold_floor` | real NOT NULL |
| `threshold_ceiling` | real NOT NULL |
| `static_threshold` | real NOT NULL |
| `candidate_threshold` | real |
| `applied_threshold` | real NOT NULL |
| `decision` | text NOT NULL CHECK (decision IN ('applied', 'shadow_only', 'held_hysteresis', 'held_cooldown', 'held_wake_floor', 'insufficient', 'below_bar', 'mode_off')) |
| `detail` | jsonb NOT NULL DEFAULT '{}'::jsonb |

Migration `20261014150000_threshold_pass_runs.sql` added `fire`, `weighted_by_source` and `below_bar`. `fire` is a threshold on the confidence of every fire of the steerer `steerer_id` names (`detail.steerer` holds its name). `weighted_by_source` counts the `operator` and `session_reply` labels of the last 30 days, each at the weight set in `guard.threshold.weight.*`, with `detail.by_source` holding the raw `k`, `n` and the weight per source. `below_bar` means enough weighted labels, but no confidence bin with a Wilson lower bound at or above the precision bar, so the threshold in force is kept; `insufficient` means fewer weighted labels than `guard.threshold.min_labelled`.

### `steering.threshold_pass_runs`

Added in migration `20261014150000_threshold_pass_runs.sql`; nothing writes or reads it since the pass stopped recording its runs, and the rows it holds stay. One row per `eval.rollups` generation the threshold pass handled, written whether or not the pass wrote threshold rows. `outcome` is `wrote` (rows written with labels counted), `no_labels` (rows written, no label counted), `mode_off` (`guard.threshold.mode` is off, rows written with decision `mode_off`), `no_calibration_rows` (no steerer to calibrate, so no row written) or `error` (the pass failed; `attempts` counts the tries and `detail.error` holds the last message). `n_by_source` holds the labelled fires counted per `fire:<steerer>` and per label source before weighting.

| Column | Definition |
|---|---|
| `rollup_id` | bigint PRIMARY KEY |
| `first_ran_at` | timestamptz NOT NULL DEFAULT now() |
| `last_ran_at` | timestamptz NOT NULL DEFAULT now() |
| `attempts` | integer NOT NULL DEFAULT 1 CHECK (attempts >= 1) |
| `outcome` | text NOT NULL CHECK (outcome IN ('wrote', 'no_labels', 'mode_off', 'no_calibration_rows', 'error')) |
| `threshold_mode` | text NOT NULL CHECK (threshold_mode IN ('off', 'shadow', 'apply')) |
| `rows_written` | integer NOT NULL CHECK (rows_written >= 0) |
| `applied` | integer NOT NULL CHECK (applied >= 0) |
| `n_by_source` | jsonb NOT NULL DEFAULT '{}'::jsonb |
| `detail` | jsonb NOT NULL DEFAULT '{}'::jsonb |

### `steering.wiring_findings`

Added in migration `20261114220000_steering_wiring_findings.sql` (temet-ai/mike#225). One row per feature the liveness checks found wired but doing nothing, keyed by `(check_kind, subject)`. The row stays open (`resolved_at` NULL) with its figure refreshed on every pass until a check finds the subject healthy; a subject that fails again reopens its row with a new `first_seen`. `figure_changed_at` moves only when `figure_value` moves. A pass writes its findings and resolves the checked kinds' other open rows in one statement.

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `check_kind` | text NOT NULL CHECK (btrim(check_kind) <> '') |
| `subject` | text NOT NULL CHECK (btrim(subject) <> ''), UNIQUE with `check_kind` |
| `figure_value` | double precision NOT NULL |
| `figure_text` | text NOT NULL |
| `first_seen` | timestamptz NOT NULL DEFAULT now() |
| `last_seen` | timestamptz NOT NULL DEFAULT now() |
| `figure_changed_at` | timestamptz NOT NULL DEFAULT now() |
| `resolved_at` | timestamptz |

### `memory.directive_proposals` and `memory.directive_proposal_evidence`

Added in migration `20260925000802_directive_proposals.sql` (JC18). A proposal is a candidate standing directive found by SQL: a source (`repeated_directive`; `confirmed_handback` is on history rows only), a scope (`project`, `no_project`, `operator`), a class and polarity, a deterministic `proposed_text` from the operator's own words (whole), counts and window, `rollup_id`, and a lifecycle (`open`, `approved`, `rejected`, `superseded`, `expired`). One open proposal per key (partial unique index `uq_directive_proposals_open_key`). Evidence rows reference the dossier entry or evaluation behind each item; the operator's message is read in full at display time. The migration adds the `directive_proposer` toggle (off).

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `uuid` | uuid NOT NULL DEFAULT gen_random_uuid() UNIQUE |
| `source` | text NOT NULL CHECK (source IN ('repeated_directive', 'confirmed_handback', 'recurring_failure_tag', 'recurring_pattern')) |
| `scope` | text NOT NULL CHECK (scope IN ('project', 'no_project', 'operator')) |
| `project_id` | bigint REFERENCES projects.projects(id) ON DELETE SET NULL |
| `class` | text NOT NULL CHECK (length(class) BETWEEN 1 AND 200) |
| `polarity` | text NOT NULL DEFAULT 'none' CHECK (polarity IN ('allow', 'forbid', 'none')) |
| `status` | text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'approved', 'rejected', 'superseded', 'expired')) |
| `proposed_kind` | text NOT NULL CHECK (proposed_kind IN ('correction', 'convention', 'warning', 'preference')) |
| `proposed_text` | text NOT NULL |
| `evidence_count` | integer NOT NULL CHECK (evidence_count > 0) |
| `session_count` | integer NOT NULL CHECK (session_count > 0) |
| `first_evidence_at` | timestamptz NOT NULL |
| `last_evidence_at` | timestamptz NOT NULL |
| `window_days` | integer NOT NULL CHECK (window_days > 0) |
| `rollup_id` | bigint NOT NULL |
| `proposer_version` | text NOT NULL |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `decided_at` | timestamptz |
| `decision_note` | text |
| `approved_text` | text |
| `superseded_by` | bigint REFERENCES memory.directive_proposals(id) ON DELETE SET NULL |

### `memory.directive_withdrawals`

Added in migration `20270101001500_directive_withdrawals.sql`. One row for each directive that mike withdrew because the operator did not write the prompt, and for each standing-preference proposal that expired because too few sessions still support it. The statement that changes the row writes the history as well.

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `entry_id` | bigint REFERENCES memory.dossier_entries(id) ON DELETE CASCADE |
| `proposal_id` | bigint REFERENCES memory.directive_proposals(id) ON DELETE CASCADE; exactly one of the two is set |
| `reason` | text NOT NULL: `not_the_operators_prompt` for an entry, `too_few_sessions_left` for a proposal |
| `facts` | jsonb NOT NULL: `opened_by` and `prompt_kind`, or `sessions_left` and `sessions_needed` |
| `before`, `after` | jsonb NOT NULL: the columns the withdrawal changes, before and after it |
| `withdrawn_at` | timestamptz NOT NULL DEFAULT now() |
| `restored_at`, `restored_because` | set together; `the_operator_wrote_it` when mike learns that the operator wrote the prompt after all, else `by_hand` |

A row has at most one withdrawal that is not restored. `memory.restore_directive_withdrawals(ids bigint[] DEFAULT NULL, because text DEFAULT 'by_hand')` gives back all of them, or those with the given ids. It returns one row per withdrawal. `restored` is false for a row that no longer equals `after`, and for a proposal when a newer one of the same kind is open. Neither is touched. What is restored by hand is not withdrawn again.

## Domain: `mailbox`

### `mailbox.runtime_notifications`

One row per message, cascading on message deletion. Stores a bounded external queue
attempt (`attempted`, `queued`, `uncertain`, `failed`), timestamps and diagnostic detail.
Queue acceptance is not consumption: mailbox acknowledgements settle delivery separately.
Selection excludes already attempted notifications so old external mail cannot starve
new messages or managed delivery.

Added in migration `20260630000002_session_mailbox.sql`. Inter-session message delivery and reminder injection tracking.

### `mailbox.messages`

One row per inter-session message. States, in order: queued (`claimed_at IS NULL`) → claimed by a turn
for injection (`claimed_at IS NOT NULL`) → sent (`sent_request_id IS NOT NULL`) → **consumed**
(`consumed_at IS NOT NULL`, explicit ack) or **dead-lettered** (`dead_lettered_at IS NOT NULL`, redelivery
cap reached without an ack). `consumed_at`/`dead_lettered_at`/`delivery_attempts` were added in migration
`20260710000001_mailbox_redelivery.sql` ([issue #169](https://github.com/temet-ai/mike-private/issues/169)):
a sent-but-unconsumed row is redelivered on later eligible primary turns rather than delivered exactly once,
closing the gap where injected-on-the-wire content never enters the recipient's own conversation history and
is gone from its context on the next turn.

The `from_session_id` is a convenience reply pointer — not an identity or auth claim. It is NULL for anonymous
sends and SET NULL if the sending session is deleted.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `message_uuid` | `UUID NOT NULL UNIQUE` | Stable surrogate |
| `to_session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `from_session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL; optional reply pointer |
| `body` | `TEXT NOT NULL` | Message text |
| `queued_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When message was queued |
| `claimed_at` | `TIMESTAMPTZ NULL` | Two-phase sentinel: set when a turn claims this row for injection, so no other path delivers it, and followed by `sent_at` once it went out. A claim over five minutes old with no delivery recorded was left by a process that stopped in between; `release_abandoned_claims` clears it at boot and in the mailbox reaper, so the message is delivered after all. |
| `sent_request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; request that first carried this message as an injected reminder |
| `sent_at` | `TIMESTAMPTZ NULL` | Timestamp of the first delivery (set alongside `sent_request_id`). Cleared with `claimed_at` and `sent_request_id` when upstream turned the request that carried the message away (anything but 400, 413 and 422) or never answered it, so it is delivered again |
| `consumed_at` | `TIMESTAMPTZ NULL` | Stamped by `POST /api/sessions/{id}/messages/{uuid}/ack` — explicit recipient acknowledgment; stops redelivery |
| `dead_lettered_at` | `TIMESTAMPTZ NULL` | Stamped when `delivery_attempts` reaches `mailbox_redelivery_max_attempts` without an ack — stops redelivery |
| `delivery_attempts` | `INT NOT NULL DEFAULT 0` | Count of successful envelope injections (first send + every redelivery) |
| `channel_delivered_at` | `TIMESTAMPTZ NULL` | Added by `20260923180000_mailbox_channel_delivery.sql`. Stamped when a session's `mike-mcp` claims the message for its channel; every other delivery path then leaves it alone |
| `channel_claim` | `UUID NULL` | Added by `20261231226000_channel_claim_can_be_repeated.sql`. The `claim_id` of the claim that last stamped `channel_delivered_at`. The same id gets the message again, so a claim whose answer was lost can be repeated; any other claim does not, unless the message was released first (`channel_delivered_at` NULL) |
| `reply_origin` | `TEXT NULL` | Added by `20270101002000_routing_evidence.sql`. Who named the message this one answers; CHECK `sender` (the sending session's own call), `reply_action` (picked with Reply in the conversation view; who pressed it is not known), `inferred` (mike worked it out, `api/mail_reply_link.rs`), `newest` (a client took the newest message because mike did not decide), `none` (mike decided that it answers nothing). NULL: not said, which is every message before 27 December 2026 |
| `held_until_turn` | `BOOLEAN NOT NULL DEFAULT false` | Added by `20261114190000_fleet_decisions.sql`. The fleet wake check judged that the message need not wake its seat; the channel claim skips it while the check is on, the drain delivers it with the seat's next turn. Lifting the hold (true to false, by `release_held_message` when the wake check answers `wake`) publishes `proxy.row_changed`, as does releasing a claim (`claimed_at` back to NULL, `unclaim_message`, `release_abandoned_claims`), since `20261120166100`: the channel claim and the dead-letter revive remember per recipient that they found nothing until the mailbox changes. Setting `claimed_at` publishes nothing |

**Indexes:**
- `idx_mailbox_messages_from_session`: `from_session_id WHERE NOT NULL` (BTree partial) — reply pointer queries
- `idx_mailbox_messages_sent_request`: `sent_request_id WHERE NOT NULL` (BTree partial) — delivery confirmation
- `idx_mailbox_messages_pending`: `(to_session_id, id) WHERE sent_request_id IS NULL` (BTree partial) — reload/drain lookup: never-sent rows for one recipient, oldest first
- `idx_mailbox_messages_sender_unnotified`: `(queued_at) WHERE sender_notified_at IS NULL AND from_session_id IS NOT NULL AND to_session_id IS NOT NULL AND sent_at IS NULL` (BTree partial) — the mailbox reaper tells a sender once when its message was not delivered, and `sender_notified_at` records that it did
- `idx_mailbox_messages_redelivery`: `(to_session_id, id) WHERE consumed_at IS NULL AND dead_lettered_at IS NULL AND sent_at IS NOT NULL` (BTree partial) — reload/drain lookup: already-sent, still-eligible rows for one recipient, oldest first

**Staleness/dead-letter visibility** ([issue #166](https://github.com/temet-ai/mike-private/issues/166)):
`GET /api/sessions/{id}/messages` computes `pending_minutes` and `stale` at read time for any row
with `status == "pending"` — no schema change, just a projection against `queued_at` and the
`mailbox_stale_minutes` setting (default `10`, env `MIKE_MAILBOX_STALE_MINUTES`, `/api/settings`
key `mailbox_stale_minutes`). Both fields are `null` for `claimed`/`delivered`/`consumed`/`dead_lettered` rows.
`status` is derived most-terminal-first: `consumed` > `dead_lettered` > `delivered` > `claimed` > `pending`.

**Redelivery** ([issue #169](https://github.com/temet-ai/mike-private/issues/169)): governed by the
session-scoped `mailbox_redelivery` feature toggle (default ON — OFF reverts to first-delivery-only, never
zero delivery) and the `mailbox_redelivery_max_attempts` boot setting (default `5`, env
`MIKE_MAILBOX_REDELIVERY_MAX_ATTEMPTS`; counts the first send as attempt 1). The envelope
(`envelope_mailbox_message`) carries the exact `curl -X POST .../messages/{uuid}/ack` command so the
recipient can stop redelivery directly rather than relying on the pre-#169 restate-it-yourself fallback,
which remains as a fallback for a recipient that never runs the curl.

**Ack contract** — `POST /api/sessions/{id}/messages/{uuid}/ack`: `404` when `{id}`/`{uuid}` do not name a
row addressed to that session; `503` when persistence is disabled; **`200` idempotent** (not `409`) when the
row was already consumed — returns the ORIGINAL `consumed_at`, since a retried ack from a flaky network is
indistinguishable from a first ack and should not fail. `200` `{ message_uuid, consumed_at }` on success.
Acking also drops any in-memory redelivery entry for that message immediately (`RequestStore::remove_mailbox_reminder`)
rather than waiting for the next drain's `bump_redelivery_attempt` call to fail closed.

### `mailbox.message_context_items`

Added by `20260810100004_mailbox_message_context.sql`. Structured context items attached to a
mailbox message — a request id, a commit sha, a URL — deep-linking pointers the recipient can jump
to, distinct from the free-text body. `kind` is a closed set, revalidated at the REST layer so an
unknown kind 400s naming it. Written with the message by
`store/persistence/mailbox/thread_send.rs` (`insert_message_with_context`, the `context` field of
a send); read back by `session_reads.rs` and `thread_reads.rs` into the message DTOs.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `message_id` | `BIGINT NOT NULL` | FK → `mailbox.messages(id)` ON DELETE CASCADE |
| `kind` | `TEXT NOT NULL` | CHECK `IN ('request', 'session', 'thread', 'message', 'commit', 'file', 'issue', 'url', 'note')` |
| `value` | `TEXT NOT NULL` | The pointer (id, sha, path, URL, ...) |
| `label` | `TEXT NULL` | Optional display label |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_mailbox_message_context_items_message`: `message_id` (BTree)

---


### `mailbox.failed_sends`

Added in migration `20260709000001_mailbox_failed_sends.sql` ([issue #166](https://github.com/temet-ai/mike-private/issues/166)).
Durable, queryable evidence for an unsuccessful `POST /api/sessions/{to}/message` — previously a
wrong-recipient guess or malformed request left zero trace anywhere.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `attempted_by_session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL; resolved from the caller's `from` UUID when supplied and known, else NULL — never fails the write |
| `attempted_to` | `TEXT NOT NULL` | The raw recipient string the caller passed, stored verbatim even when it resolves to no session |
| `reason` | `TEXT NOT NULL` | `CHECK`-constrained to the `mailbox_error()` taxonomy: `empty_message`, `invalid_from_session_id`, `session_not_found`, `from_session_not_found`, `database_error` |
| `attempted_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When the failed attempt happened |
| `request_id` | `BIGINT NULL` | FK → `requests.requests(id)` ON DELETE SET NULL; the request the send happened during, when known |

**Indexes:** partial BTree on both FKs (sparse columns, matching `mailbox.messages`' idiom); BRIN
on `attempted_at` (append-mostly time series).

---

### `mailbox.threads`

Added by `20260810100001_mailbox_threads.sql`, which also gave `mailbox.messages` its `thread_id`
(FK → `mailbox.threads(id)` ON DELETE SET NULL) and `in_reply_to_id` columns. A conversation thread
between sessions: the unit an operator lists, filters, tags and resolves. Surfaced by
`GET`/`POST /api/threads`, `GET /api/threads/{thread_uuid}` (`read_thread`),
`POST /api/threads/{thread_uuid}/message`, `POST /api/threads/{thread_uuid}/resolve`
(`resolve_thread`) and `GET /api/sessions/{id}/threads` (`get_session_threads`); persistence in
`store/persistence/mailbox/thread_core.rs`, `thread_send.rs`, `thread_reads.rs` and
`thread_summaries_tail.sql`. Project knowledge search (`project_knowledge/search.sql`) ranks thread
messages too.

`project_id` is placed by trigger `messages_place_thread_in_project` (AFTER INSERT OR UPDATE OF
`thread_id` on `mailbox.messages`, `20261006000000_comms_thread_project_and_tags.sql`) from the
participants' real project (`mailbox.thread_project_id()`), so no thread sits under the
"(no project)" placeholder. `fleet_uuid` (`20261005020000_fleet_comms_thread.sql`) marks a fleet's
comms thread — one per fleet, `thread_uuid = fleet_uuid` — into which `mailbox.file_fleet_mail()`
files mail to or from the fleet's seats that has no thread of its own. Row changes NOTIFY through
`trg_mailbox_threads_row_changed` / `trg_mailbox_threads_row_changed_update`
(`20260810100002_mailbox_row_change_triggers.sql`, redefined by
`20261102240000_row_changed_notify_only_on_relevant_change.sql` to fire on UPDATE only when a
column changed).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `thread_uuid` | `UUID NOT NULL UNIQUE` | Stable surrogate; the id in routes and tool answers |
| `subject` | `TEXT NOT NULL` | |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` ON DELETE SET NULL; placed by trigger, see above |
| `created_by_session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL; counted as a participant |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `last_message_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Bumped on every message appended (new send, reply, or retroactive adoption); the sort key of the recent-threads views |
| `resolved_at` | `TIMESTAMPTZ NULL` | Set once by `POST /api/threads/{thread_uuid}/resolve` |
| `fleet_uuid` | `UUID NULL` | Set on a fleet's comms thread; unique where set |

**Indexes:**
- `idx_mailbox_threads_project_recent`: `(project_id, last_message_at DESC)` (BTree) — `GET /api/threads?project=`
- `idx_mailbox_threads_created_by`: `created_by_session_id WHERE created_by_session_id IS NOT NULL` (BTree partial)
- `threads_fleet_uuid`: `fleet_uuid WHERE fleet_uuid IS NOT NULL` (BTree unique partial)

---

### `mailbox.tags`

Added by `20260810100003_mailbox_tags.sql`. Open vocabulary of thread tags, interned on demand: an
unknown code on a send is inserted here, not rejected (`attach_tags_to_thread`,
`store/persistence/mailbox/tags.rs`). Tags attach to threads, not messages. Since
`20261006000000_comms_thread_project_and_tags.sql` a code is stored normalized by
`mailbox.normalize_tag()` — lower case, spaces as hyphens, a leading `#` dropped, a bare number as
`issue-<n>`, and nothing without a letter — enforced by CHECK; that migration rewrote the existing
rows and moved their `thread_tags`. `GET /api/tags` lists every tag with its usage count.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `code` | `TEXT NOT NULL UNIQUE` | The normalized tag |
| `hue` | `SMALLINT NULL` | Read into the tag DTO; nothing writes it today |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- `tags_code_normalized`: `code = mailbox.normalize_tag(code)`

Seeded (ids assigned by the identity sequence): `handoff`, `blocked`, `review`, `merge`,
`redeploy`, `heads-up`, `question`, `decision`.

---

### `mailbox.thread_tags`

Added by `20260810100003_mailbox_tags.sql`. The many-to-many between threads and tags. Written by
`attach_tags_to_thread` (`store/persistence/mailbox/tags.rs`); read by the thread listings
(`thread_reads.rs`, `thread_summaries_tail.sql`) and the `GET /api/tags` usage count.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT NOT NULL` | FK → `mailbox.threads(id)` ON DELETE CASCADE |
| `tag_id` | `BIGINT NOT NULL` | FK → `mailbox.tags(id)` ON DELETE CASCADE |

**Constraints:**
- PRIMARY KEY `(thread_id, tag_id)`

**Indexes:**
- `idx_mailbox_thread_tags_tag`: `tag_id` (BTree)

---




## Domain: `remote_control`

Added in migration `20260903000001_remote_control_channel.sql` ([issue #230](https://github.com/temet-ai/mike-private/issues/230)) —
capture for the Remote Control channel every Claude Code session opens to `api.anthropic.com` under
`/v1/code/sessions/<cse_id>/...`. These requests carry no `x-claude-code-session-id` header, so they
are keyed on the `cse_` id parsed from the URL path instead. Each table has its own section at the
end of this domain; the prose here covers what `20260908000003_remote_control_session_link.sql`
([issues temet-ai/mike-private#231/#232](https://github.com/temet-ai/mike-private/issues/231)) added on top of it.

**`remote_control.channels`** gained five columns and a channel-to-session link (migration
`20261224100002` later dropped its `client_version`; the session row's `client_version` holds the
version). `local_session_uuid`, `local_cwd` and the client version were read from the first kept `attachment` or `system` payload item
that carries `payload.sessionId` (every sampled `attachment` payload did) — see
`proxy::remote_control::route::payload::payload_session_link`. They are first-write-wins as a set: a
session does not change its own identity, working directory or client version mid-run, so once
`local_session_uuid` is set, none of the three move again. `session_id` (present since migration
20260903000001 but never written until now) resolves lazily from `local_session_uuid` against
`sessions.sessions.session_uuid` and then stays sticky — the lookup only runs while it is still NULL.
`post_turn_summary` and `post_turn_summary_at` are `PUT /worker`'s other shape: instead of the
`idle`/`running`/`requires_action` `worker_status` enum, some calls carry
`external_metadata.post_turn_summary`, a free-text statement of what the session just did, kept as
JSONB exactly as sent. Latest-write-wins, like `worker_status` — a running statement, not an identity
fact.

**`remote_control.worker_status_transitions`** is new: one row per observed change in a channel's
`worker_status`, appended only when the incoming status differs from what was stored — never on every
heartbeat. `worker_status`/`worker_status_at` on the channel row stay the current reading; this table
is the history they cannot hold on their own. `from_status` is `NULL` for a channel's first-ever
observed status. No `CHECK` on `from_status`/`to_status`: the vocabulary is open, matching
`channels.worker_status` itself. Read via `PersistHandle::fetch_worker_status_history(session_uuid,
limit)`, newest first, across every channel that has ever linked to the session (a reconnect mints a
new `cse_` id and therefore a new channel row). Its production caller today is a best-effort flapping
check (`proxy::remote_control::capture::persist::warn_on_flapping_status`), run after a call that
carried a `worker_status`: three or more transitions inside sixty seconds log a warning. No REST or
MCP route consumes the history directly yet.

**Read surface.** `PersistHandle::fetch_channel_snapshots(session_uuids)` is the batch read the
workspace roster merge (`store::persistence::workspace::roster`, documented in the `workspace` domain
below) uses — cse_id, the link, both heartbeat/idle/interval readings, `worker_status` +
`worker_status_at`, a computed `stream_open` boolean (`stream_opened_at IS NOT NULL AND
(stream_closed_at IS NULL OR stream_closed_at < stream_opened_at)`) alongside the raw
`stream_opened_at`, `last_delivery_at`, and the post-turn-summary pair. It reads `channels` only,
never `calls` — `calls` grows by roughly 180,000 rows a day and neither the roster nor any liveness
query may scan it.

**`remote_control.injections`** (migration
`20260908000004_remote_control_injections.sql`) stores the exact bytes of each
mike-authored mailbox frame, its event UUID, channel and mailbox message, and
the reservation, emission, failure and acknowledgement timestamps. These
frames have no SSE `id:` line, so they leave the client's upstream sequence
cursor untouched. A database reservation and mailbox claim precede emission;
a failed or timed-out emission releases the claim for ordinary turn delivery.
Successful emission delays retry for thirty seconds while the client replies.

Only a captured `POST /worker/events/delivery` update with
`status: "received"`, the same event UUID and the same channel stamps
`acked_at`/`ack_call_id` and the mailbox's `sent_at`/`consumed_at`. Duplicate
acknowledgements preserve the first timestamps and do not increment attempts.
`sent_request_id` stays NULL: an SSE delivery has no inference request ID.
An acknowledgement proves client receipt; it does not prove that the model
acted on the message. The delivery request and upstream response continue
unchanged, including any upstream rejection of a locally minted event ID.

Stream ownership is process-local, with cleanup scoped to the exact connection.
Closing an older connection also leaves a newer connection's database
`stream_closed_at` unchanged. Upstream bytes remain in their original order;
the relay inserts frames only between complete SSE events, with bounded wake
deadlines even while the client applies backpressure.

---

### `remote_control.channels`

Added by `20260903000001_remote_control_channel.sql`; the link and summary columns by
`20260908000003_remote_control_session_link.sql`. One row per Remote Control `cse_` channel, with
the liveness facts rolled up so the liveness query and the workspace roster never scan
`remote_control.calls`. The capture path (`proxy::remote_control::capture::persist`, through
`store/persistence/remote_control/touch_channel.sql` and `record_calls.sql`) upserts the row on
every call, so it takes ~180,000 updates a day; the table is created `WITH (fillfactor = 70,
autovacuum_vacuum_scale_factor = 0.05, autovacuum_vacuum_threshold = 25)` so those updates stay
heap-only, and none of the hot columns is indexed. `session_id` is resolved from
`local_session_uuid` (`link_channel_from_request_body.sql`, the sweep in `link_sweep.rs`) and then
stays sticky. Read by `fetch_channel_snapshots` (the roster merge), `fetch_worker_status_history`,
the launch channel checks (`launch/channel_exists.sql`, `session_has_channel.sql`), the steering
promotion reach query, `renew_lease_on_heartbeat.sql` and the session-flow cursor.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `cse_id` | `TEXT NOT NULL UNIQUE` | The `cse_` id from `/v1/code/sessions/<cse_id>/...`; the natural key |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL; resolved lazily from `local_session_uuid`, sticky once set |
| `client_session_id` | `TEXT NULL` | The `session_id` field inside the payloads (repeats `cse_id` in the 2.1.259 client); stored so a divergence is visible |
| `worker_epoch` | `BIGINT NULL` | The worker generation the client addresses; from `POST /bridge`, echoed on worker calls |
| `first_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `last_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Touched by every call on the channel |
| `last_heartbeat_at` | `TIMESTAMPTZ NULL` | Last `POST /worker/heartbeat` |
| `last_idle_seconds` | `INTEGER NULL` | `idle_seconds` from the last heartbeat body (client `idleTracker`) |
| `last_heartbeat_interval_seconds` | `INTEGER NULL` | `current_interval_seconds` from the same heartbeat |
| `worker_status` | `TEXT NULL` | Latest `PUT /worker` status; open set, no CHECK |
| `worker_status_at` | `TIMESTAMPTZ NULL` | |
| `last_delivery_at` | `TIMESTAMPTZ NULL` | Last `POST /worker/events/delivery` |
| `stream_opened_at` | `TIMESTAMPTZ NULL` | `GET /worker/events/stream` opened |
| `stream_closed_at` | `TIMESTAMPTZ NULL` | That stream closed |
| `local_session_uuid` | `UUID NULL` | The local session, from the first kept `attachment`/`system` payload carrying `payload.sessionId`; first-write-wins |
| `local_cwd` | `TEXT NULL` | `payload.cwd` from the same payload; first-write-wins |
| `post_turn_summary` | `JSONB NULL` | `external_metadata.post_turn_summary` from the latest `PUT /worker` that carried one; latest-wins |
| `post_turn_summary_at` | `TIMESTAMPTZ NULL` | |

**Constraints:**
- `channels_last_idle_seconds_nonneg`: `last_idle_seconds IS NULL OR last_idle_seconds >= 0`
- `channels_heartbeat_interval_positive`: `last_heartbeat_interval_seconds IS NULL OR last_heartbeat_interval_seconds > 0`

**Indexes:**
- `idx_rc_channels_session_id`: `session_id WHERE session_id IS NOT NULL` (BTree partial)
- `brin_rc_channels_first_seen_at`: `first_seen_at` (BRIN, `pages_per_range = 32`)
- `idx_rc_channels_local_session_uuid`: `local_session_uuid WHERE local_session_uuid IS NOT NULL` (BTree partial)

---

### `remote_control.calls`

Added by `20260903000001_remote_control_channel.sql`. One row per HTTP call on a channel, recorded
once after the response completes by `record_calls.sql` (bound from
`proxy::remote_control::capture` in channel batches); the one exception is
`/worker/events/stream`, whose row opens with `completed_at` NULL and is closed later. Which paths
store full bodies is decided by `KNOWN_ENDPOINTS` / the body-capture policy in
`proxy/remote_control/route.rs`, not here: `request_body IS NULL AND request_body_size IS NOT NULL`
means a body existed and its bytes were not stored; `request_body_size IS NULL` means there was no
body. A batch call's own `request_body` is NULL while its kept items live in
`remote_control.call_payloads`; the size and digest still describe the whole batch. The CHECKs
refuse any stored body whose length disagrees with its recorded size, so a slice cannot be written.
Grows by ~180,000 rows a day; no roster or liveness query may scan it.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `channel_id` | `BIGINT NOT NULL` | FK → `remote_control.channels(id)` ON DELETE CASCADE |
| `method_id` | `BIGINT NOT NULL` | FK → `requests.methods(id)`; deliberately unindexed |
| `path` | `TEXT NOT NULL` | The suffix after `/v1/code/sessions/<cse_id>` (`/worker/heartbeat`, `/worker/events`, `/bridge`, ...); text, not a vocabulary id, to avoid row-lock contention on the write path |
| `http_status` | `INTEGER NULL` | |
| `request_body` | `BYTEA NULL` | Full request bytes, or NULL when the policy elided them |
| `request_body_sha256` | `BYTEA NULL` | Raw 32-byte digest; a fingerprint, never a key |
| `request_body_size` | `INTEGER NULL` | NULL = no body; 0 = an empty one |
| `response_body` | `BYTEA NULL` | |
| `response_body_sha256` | `BYTEA NULL` | |
| `response_body_size` | `INTEGER NULL` | |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `completed_at` | `TIMESTAMPTZ NULL` | NULL while a call is open (only the SSE stream) |
| `payload_count` | `INTEGER NULL` | Items the batch held; NULL for a call with no batch |
| `payload_kept_count` | `INTEGER NULL` | Items that became `call_payloads` rows |
| `payload_type_counts` | `JSONB NULL` | Item counts by payload type, including the dropped types |
| `is_compaction` | `BOOLEAN NULL` | From `POST /worker/internal-events`; NULL on every other path |
| `session_agent_id` | `TEXT NULL` | From the same envelope: the sub-agent that produced the event |
| `preserved_event_ids` | `TEXT[] NULL` | From the same envelope: the events that survived a context compaction |

**Constraints:**
- `calls_request_sha_is_sha256`: `request_body_sha256 IS NULL OR octet_length(request_body_sha256) = 32`
- `calls_response_sha_is_sha256`: `response_body_sha256 IS NULL OR octet_length(response_body_sha256) = 32`
- `calls_request_body_size_nonneg`: `request_body_size IS NULL OR request_body_size >= 0`
- `calls_response_body_size_nonneg`: `response_body_size IS NULL OR response_body_size >= 0`
- `calls_request_body_is_whole`: `request_body IS NULL OR octet_length(request_body) = request_body_size`
- `calls_response_body_is_whole`: `response_body IS NULL OR octet_length(response_body) = response_body_size`
- `calls_payload_counts_nonneg`: both counts NULL or `>= 0`
- `calls_payload_kept_within_count`: `(payload_count IS NULL) = (payload_kept_count IS NULL)` and `payload_kept_count <= payload_count`

**Indexes:**
- `idx_rc_calls_channel_created_at`: `(channel_id, created_at DESC)` (BTree) — the per-channel call history, and the channel FK's cascade
- `brin_rc_calls_created_at`: `created_at` (BRIN, `pages_per_range = 32`)

---

### `remote_control.call_payloads`

Added by `20260903000001_remote_control_channel.sql`. One row per payload item of a batch Remote
Control call (`POST /worker/events`, up to 100 `{payload, ephemeral?}` items) that the capture policy
KEPT. Items whose bytes duplicate what `/v1/messages` already captures (`stream_event`, `user`,
`assistant`, `message`) get no row — they are only counted in the parent call's
`payload_type_counts` — so a `permission_request`, `task_status`, `session_state_changed` or any
unrecognised type is stored once, in full. Written by `record_calls.sql`; the proxy reads the
`attachment`/`system` items for the session link before storage, and no production query reads this
table today (integration tests only).

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `call_id` | `BIGINT NOT NULL` | FK → `remote_control.calls(id)` ON DELETE CASCADE |
| `ordinal` | `INTEGER NOT NULL` | Zero-based position within the batch, preserved although dropped items get no row |
| `payload_type` | `TEXT NOT NULL` | The client's own payload `type`; open set, no CHECK |
| `body` | `BYTEA NOT NULL` | The item's exact original bytes, sliced from the request body with no reserialization |
| `body_sha256` | `BYTEA NOT NULL` | |
| `body_size` | `INTEGER NOT NULL` | |
| `created_at` | `TIMESTAMPTZ NOT NULL` | Copied from the parent call (deliberate denormalization for type-scoped, time-ranged reads) |

**Constraints:**
- `call_payloads_ordinal_nonneg`: `ordinal >= 0`
- `call_payloads_sha_is_sha256`: `octet_length(body_sha256) = 32`
- `call_payloads_body_size_nonneg`: `body_size >= 0`
- `call_payloads_body_is_whole`: `octet_length(body) = body_size`
- `call_payloads_one_row_per_item`: UNIQUE `(call_id, ordinal)` — also the call FK's index and the ordered per-call read

**Indexes:**
- `idx_rc_call_payloads_type_created_at`: `(payload_type, created_at DESC)` (BTree)

---

### `remote_control.worker_status_transitions`

Added by `20260908000003_remote_control_session_link.sql`. One row per observed change in a
channel's `worker_status`, appended set-based inside `record_calls.sql` only when the incoming
status differs from what was stored — never on every heartbeat. `worker_status`/`worker_status_at`
on the channel row stay the current reading; this table is the history they cannot hold. Read by
`PersistHandle::fetch_worker_status_history` (`store/persistence/remote_control/reads.rs`; its
production caller is the flapping warning in `proxy::remote_control::capture::persist`) and the
session-flow status and cursor queries (`session_flow/status.rs`, `cursor.rs`). No REST or MCP
route reads it directly.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `channel_id` | `BIGINT NOT NULL` | FK → `remote_control.channels(id)` ON DELETE CASCADE |
| `from_status` | `TEXT NULL` | NULL for a channel's first observed status; open vocabulary, no CHECK |
| `to_status` | `TEXT NOT NULL` | |
| `observed_at` | `TIMESTAMPTZ NOT NULL` | The `worker_status_at` the transitioning call carried, not write time |
| `call_id` | `BIGINT NULL` | FK → `remote_control.calls(id)` ON DELETE SET NULL; the call that carried the status, when known |

**Indexes:**
- `idx_rc_worker_status_transitions_channel_observed`: `(channel_id, observed_at DESC)` (BTree)

---

### `remote_control.injections`

Added by `20260908000004_remote_control_injections.sql`; `source_kind`/`source_id` by
`20260916020000_push_wake_injection_sources.sql` ([issue #255](https://github.com/temet-ai/mike-private/issues/255));
`carried_request_id` by `20260923153500_injection_carried_request.sql`. The exact bytes of every
mike-authored, id-less SSE frame pushed into a session's live Remote Control reply stream, including
unsuccessful attempts: a database reservation (`reserve_injection.sql`,
`reserve_steerer_injection.sql`, `reserve_unclaimed_injection.sql`) and the source's claim precede
emission; `finish_injection.sql` stamps `emitted_at` or `failed_at`; only a captured
`POST /worker/events/delivery` with `status: "received"` and the same event UUID stamps `acked_at`
(`ack_injections.sql`, `ack_steering_interventions.sql`), which also consumes the mailbox row or
acks the intervention. `release_stale_mailbox_push.sql` returns an unacked mailbox push to ordinary
turn delivery. Once a later request body carries the acked reminder, `stamp_push_carriers.sql`
records it in `carried_request_id` and back-fills the source's `sent_request_id`. An ack proves
client receipt, not that the model acted on the message. See the prose above for the stream
mechanics.

| Column | Type | Purpose |
|---|---|---|
| `event_id` | `UUID` | Primary key; the event UUID the frame carries and the ack names |
| `channel_id` | `BIGINT NOT NULL` | FK → `remote_control.channels(id)` ON DELETE CASCADE |
| `message_uuid` | `UUID NULL` | FK → `mailbox.messages(message_uuid)` ON DELETE SET NULL; the pushed mailbox message, when the source is `mailbox` |
| `authored_by` | `TEXT NOT NULL DEFAULT 'mike'` | CHECK `authored_by = 'mike'` |
| `frame` | `BYTEA NOT NULL` | The exact SSE frame bytes |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | Reservation time |
| `emitted_at` | `TIMESTAMPTZ NULL` | Handed to the reply stream |
| `failed_at` | `TIMESTAMPTZ NULL` | Emission failed or timed out; the claim is released |
| `acked_at` | `TIMESTAMPTZ NULL` | The addressed client reported `received`; first ack wins |
| `ack_call_id` | `BIGINT NULL` | FK → `remote_control.calls(id)` ON DELETE SET NULL; the delivery call that acked |
| `source_kind` | `TEXT NOT NULL DEFAULT 'mailbox'` | Which `ReminderSource` produced the push: `mailbox`, `steerer`, `lesson`, `diagnostic` or `recall` (no CHECK) |
| `source_id` | `TEXT NULL` | The source's own id as text (mailbox `message_uuid`, steering intervention uuid); NULL for a source with no owning row |
| `carried_request_id` | `BIGINT NULL` | The later request whose body carried the acked reminder (no FK); NULL until stamped |

**Indexes:**
- `idx_rc_injections_channel`: `channel_id` (BTree)
- `idx_rc_injections_message`: `message_uuid WHERE message_uuid IS NOT NULL` (BTree partial)
- `idx_rc_injections_ack_call`: `ack_call_id WHERE ack_call_id IS NOT NULL` (BTree partial)
- `idx_rc_injections_source`: `(source_kind, source_id) WHERE source_id IS NOT NULL` (BTree partial) — ack routing by source
- `idx_rc_injections_uncarried`: `channel_id WHERE acked_at IS NOT NULL AND carried_request_id IS NULL` (BTree partial) — acked pushes awaiting their carrier request

---






## Domain: `workspace`

Added in migration `20260707000001_workspace_core.sql` ([issue #148](https://github.com/temet-ai/mike-private/issues/148), session-coordination Phase 1).
Registration/liveness + the durable coordination-event ledger. Deliberately out of this migration (later
phases): `area_claims`, locks, `project_docs`, `agent_queries`, NOTIFY triggers, and any
`events_retention_days` settings column — Phase 1's roster is assembled handler-side over the two tables
below; no read view exists yet.

### `workspace.session_registrations`

One row per live/recent hook registration — hook/passive session presence with a liveness lease. PK = FK on
`session_id` (mirrors the `session_goals` pattern): a registration is 1:1 with a session and meaningless
without it, so it CASCADEs; `project_id` CASCADEs too, matching `sessions.sessions.project_id`'s own cascade.
No `intent` column — the register handler upserts `sessions.session_goals` instead when the hook supplies
one, rather than maintaining two competing "what is this session doing" declarations.

`lease_expires_at` is the liveness lease every roster query reads (`now() < lease_expires_at`); Phase 1 has
no expiry worker, so a stale row that is never explicitly ended simply reads as expired — read-computed, not
swept, since nothing (no claim, no lock) yet depends on it. **A lapsed lease means the session's state is
UNKNOWN, not gone** — it may be mid-burst on real traffic and simply never renewed its heartbeat, or it may
genuinely be dead; `stale` is never a synonym for `ended`, which only ever comes from an explicit `end` call.

The roster query (`fetch_workspace_roster`) additionally reads each row's most recent
`requests.requests` activity via a `LEFT JOIN LATERAL` on `idx_requests_session_created_id`
(`last_request_at`, `newest_request_number`; issue temet-ai/mike-private#129) — read-time activity truth from captured
traffic, not a stored column, `NULL` for a registration with zero captured requests. The default
(`Live`-scope) roster keeps any non-ended row whose activity lands within `HEARTBEAT_LEASE_MINUTES`
even once its own lease has lapsed, so a session generating real traffic never drops off the default
roster for want of a heartbeat; `liveness` itself is untouched by this — a row kept alive by activity
alone still reads `stale`.

**Channel-derived liveness** (issues temet-ai/mike-private#231/#234, migration `20260908000003_remote_control_session_link.sql`):
`fetch_workspace_roster` runs a second query, `fetch_channel_snapshots` (see the `remote_control`
domain below), against every roster row's session uuid and merges the result in
(`store::persistence::workspace::roster::merge_channel_snapshot`) — not a JOIN in the lease query,
since a lease and a channel are independent facts and a session can have either without the other.
When a session has a linked Remote Control channel, `liveness` is recomputed from the channel's
heartbeat recency (`heartbeat_age_seconds <= 3 * max(heartbeat_interval_seconds, 20)`, roughly a
minute at the ~20s cadence every observed client uses) instead of the registration lease, and
`liveness_source` reads `"channel"`; otherwise `liveness_source` reads `"lease"` and the original
lease-only rule applies unchanged. An explicit `Ended` (from `released_at`) always wins over either
source. This is how the roster answers "is the process actually still there" within about a minute of
a killed process, rather than waiting up to `HEARTBEAT_LEASE_MINUTES` for the lease to lapse. The
merge adds these fields to every roster row, all `None`/`false` when `channel_present` is `false`:
`channel_present`, `channel_cse_id`, `heartbeat_age_seconds`, `heartbeat_interval_seconds`,
`idle_seconds`, `session_state` (the channel's `worker_status` verbatim), `session_state_at`,
`reply_channel_open` (the inbound SSE stream), `reply_channel_opened_at`, `last_inbound_message_at`,
`post_turn_summary`, `post_turn_summary_at`, `client_version`.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT PRIMARY KEY` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `cwd` | `TEXT NOT NULL` | Raw, verbatim cwd string from the hook payload — a client-side signal, not validated against `project_id` |
| `worktree` | `TEXT NULL` | The `.claude/worktrees/<name>` segment when the hook fires inside a worktree checkout; NULL for a main-checkout session |
| `registered_via` | `TEXT NOT NULL DEFAULT 'hook'` | CHECK `IN ('hook', 'mcp', 'rest', 'passive', 'operator')`. `passive` is already a first-class value for Phase 2's back-fill (scope-rebalance R5/Q5), not a later ALTER |
| `registered_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `lease_expires_at` | `TIMESTAMPTZ NOT NULL` | Liveness lease; read-computed (`now() < lease_expires_at`), no Phase 1 expiry worker |
| `released_at` | `TIMESTAMPTZ NULL` | Explicit deregistration (register/end route). NULL is the common case — most registrations end when their lease expires, not by an explicit call |
| `pid` | `INTEGER NULL` | OS process id of the registering session, when supplied. NULL rows are never reapable — pids recycle, so no pid means no liveness check |
| `boot_id` | `TEXT NULL` | Server-derived boot identifier (`kern.boottime` / `/proc/stat btime`) captured at register time, never client-supplied. A row whose `boot_id` predates the sweeper's current boot is never reapable, since its pid may have been recycled since |
| `reaped_at` | `TIMESTAMPTZ NULL` | Set alongside `released_at` only when the staleness sweeper closed this row because its process was gone. NULL for a clean explicit end — the distinguishing signal between reaped and ended |

**Indexes:**
- `idx_session_registrations_project_lease`: `(project_id, lease_expires_at)` (BTree) — matches the roster query shape `WHERE project_id = $1 AND lease_expires_at > now()`
- `idx_session_registrations_reapable`: `boot_id WHERE released_at IS NULL AND pid IS NOT NULL` (BTree partial) — staleness sweeper's per-boot scan

**Heartbeat** ([issue #168](https://github.com/temet-ai/mike-private/issues/168)): `POST /api/workspace/heartbeat`
(`{session_id}`) renews `lease_expires_at` on the caller's active registration and returns
`mailbox.messages`' `unconsumed`/`unclaimed` inbox counts for that session in the same round-trip
(one query per count, no correlated scalars) — `404` when the session has no active (non-released)
registration. The `workspace-heartbeat` Stop hook is the sole caller: it renews the lease on every
turn boundary and blocks termination while `unconsumed > 0`, converging the instant the recipient
acks (or the message is dead-lettered).

**Project-identity unification** ([issue #148](https://github.com/temet-ai/mike-private/issues/148)):
registration keys `project_id` on the same trimmed display form captured requests already resolve
to (`extract::request::project_display_name`, applied to the hook's cwd), not the caller's absolute
path — so a repo has exactly one `projects.projects` row regardless of whether it was first seen via
registration or via traffic. `find_project_id_by_path` (backs the roster route) exact-matches first;
a leading-`/` input that misses falls back to its own canonicalization (the same trimmed-form
derivation) so a caller still passing a raw absolute cwd resolves to the one unified row instead of
404ing. Migration `20260712000003_workspace_project_identity_unification` reconciles rows created
under the pre-fix behavior (absolute-path rows renamed in place, or merged into a pre-existing
trimmed-form row when both existed).

### `workspace.event_kinds` (vocab)

Seeded: `registered` (1), `ended` (2), `expired` (3), `note` (4). `bigint identity` + `code` matches every
other vocab table in this repo (`rules.kinds`, `steering.authorities`/`modes`/`verdicts`,
`session_judges.outcomes`). The vocabulary grows in later phases: `claimed`/`released`/`conflict` arrive with
Phase 3 (claims/locks), `lock_acquired`/`lock_released`/`lock_expired`/`lock_stolen`/`lock_violation` with
Phase 4. `shipped` is cut outright — ship/correction outcomes already live in `memory.operator_turns`, not here.

### `workspace.coordination_events`

Append-only "who did what" ledger — durable rows that must survive the session TTL sweep, so
`session_id` FKs `ON DELETE SET NULL` rather than `CASCADE`. `actor_label` is denormalized at write time
(the full session UUID plus title, never a truncated prefix) to carry attribution across that sweep — after
the sweep it is the only surviving attribution, and prefixing would be a permanent, unrecoverable truncation
for zero space saved (the exact pattern `agent-behavior-and-data.md` bans).

`detail` is genuinely schemaless: its shape varies per event kind (a conflict event's peer/prefix pair looks
nothing like a lock event's token/expiry pair), and every fact the roster/board queries actually filter or
sort on (`project_id`, `session_id`, `kind_id`, `created_at`) is already its own typed column beside this JSONB.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL |
| `actor_label` | `TEXT NOT NULL` | Full session UUID + title denormalized at write time — never a prefix. The only surviving attribution once `session_id` goes NULL after the TTL sweep |
| `kind_id` | `BIGINT NOT NULL` | FK → `workspace.event_kinds(id)` ON DELETE RESTRICT |
| `subject` | `TEXT NOT NULL` | Free-text ledger subject: session UUID for `registered`/`ended`/`expired`, or the reconciliation detail for `note`. Lock name and claim prefix become subjects in later phases |
| `detail` | `JSONB NOT NULL DEFAULT '{}'` | Schemaless per-kind payload |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |

**Indexes:**
- `idx_coordination_events_project`: `(project_id, id DESC)` (BTree) — board/roster read: events for one project, most recent first
- `idx_coordination_events_session`: `session_id` (BTree)
- `idx_coordination_events_kind`: `kind_id` (BTree)
- `brin_coordination_events_created`: `created_at` BRIN — append-mostly time series, repo convention for this workload shape

### `workspace.session_notes`

Added in migration `20260920000002_session_notes.sql`. A session's own **notebook**: the notes, findings,
tasks and decisions it records for itself and for peers to retrieve. Many-per-session, unlike the 1:1
`session_goals` identity row.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGSERIAL PRIMARY KEY` | Never leaves the store layer |
| `note_uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | The stable external handle the REST and MCP surface resolves by, matching the `message_uuid`/`session_uuid` convention elsewhere in this schema |
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE — the authoring session |
| `kind` | `TEXT NOT NULL DEFAULT 'note'` | Free text, open set, no CHECK. Conventional values: `note`, `finding`, `task`, `decision`, `question` |
| `title` | `TEXT NOT NULL` | |
| `body` | `TEXT NOT NULL DEFAULT ''` | |
| `status` | `TEXT NULL` | Free text, open set. NULL for a kind with no status concept. Conventional task values: `open`, `in_progress`, `blocked`, `done` |
| `tags` | `TEXT[] NOT NULL DEFAULT '{}'` | |
| `data` | `JSONB NOT NULL DEFAULT '{}'` | The free-form payload each session shapes for itself — genuinely schemaless from the store's point of view |
| `created_at` / `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` each | |

**Row per entry, never a JSON array blob per session.** The operator's ask was for "a json structure in a
table they can edit as they need" — that is `data`. The surrounding typed columns exist because the point of
the notebook is *retrieval*: filtering by kind/status/tag, ordering and paging over a single blob column
would mean `jsonb_array_elements` on every read, discarding every index the table could otherwise carry.
The rule the schema follows: anything a real query filters or sorts on is its own column; `data` is for
structure the notebook itself does not need to interpret.

`kind` and `status` are free text with no CHECK, for the same reason `sessions.session_goals.role` is —
the vocabulary is declared by the sessions that use it, not fixed by the schema.

**No `project_id` column.** Project identity lives on `sessions.sessions` and is repointed by
`heal_project_assignment` / `assign_session_project`; a denormalised copy here would drift the moment a
session's project was reassigned after the note was written. The cross-session query
(`fetch_project_notes` — "what did the observer sessions find", a join to `session_goals.role`) goes
through `sessions.sessions` instead.

**Indexes:**
- `idx_session_notes_session_created`: `(session_id, created_at DESC)` — a session's own notes newest-first, and the FK column's own lookup
- `idx_session_notes_note_uuid` (UNIQUE): `note_uuid` — the external handle every read/update/delete resolves by
- `idx_session_notes_tags`: `tags` GIN — tag filtering is array containment (`tags @> ARRAY[$1]`), which a BTree cannot serve at all
- `idx_session_notes_data`: `data` GIN `jsonb_path_ops` — smaller and faster for containment than the default `jsonb_ops`, at the cost of the key-existence operators (`?`, `?|`, `?&`) no current query uses

### `workspace.change_events`

One record of what happened in a checkout: file changes, commits, pushes, checks, verdicts, notes, mail and
briefs, each with the paths it concerns and, where known, the session that made it. Written only while the
`change_record` toggle is on. Reference: [`CHANGE_RECORD.md`](CHANGE_RECORD.md). Added in migration
`20261005030000_change_record.sql`, which only adds the two tables and their indexes (and the two toggle names
to the `config.feature_toggles` key check), so a server on an older build that shares this database is
unaffected. `kind` has a CHECK on the ten values below.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGSERIAL PRIMARY KEY` | The order events are read in, and what a session's place points at |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `checkout` | `TEXT NOT NULL` | The repository root on the machine that recorded the event |
| `at` | `TIMESTAMPTZ NOT NULL` | When the event happened |
| `kind` | `TEXT NOT NULL` | `edit`, `shell_change`, `commit`, `push`, `check`, `verdict`, `note`, `mail`, `brief` or `task_state` |
| `session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL; the session that made it, NULL when none can be named |
| `run_id` | `TEXT NULL` | The fleet run, for a seat of a fleet |
| `task` | `TEXT NULL` | The fleet task, for a seat of a fleet |
| `paths` | `TEXT[] NOT NULL` | The files the event concerns, relative to the checkout |
| `subject` | `TEXT NOT NULL` | One line: a commit subject, a note title, the first line of a mail |
| `detail` | `JSONB NOT NULL` | Per-kind payload: the tool_use id of an edit, the candidates when no author could be named, a note's or message's id. `author` is `pending` until the first look, and `unanswered` while a row of `change_author_questions` is open. `naming` is there until the looks by code are done: how far back they look, the machine that recorded the event, the sessions by folder, and a ref move's worktrees. An open question keeps the sessions by folder in `folders` |
| `before_sha` / `after_sha` | `TEXT NULL` | Git blob ids of a file's content before and after a change; the content itself is in the repository's object store |

**Indexes:**
- `(checkout, id)` (BTree): every read is one checkout's events after a given id
- `paths` GIN: finding the events that name a file or a folder
- `project_id` (BTree) and `session_id` (partial, where not NULL): the foreign keys' own lookups
- `idx_change_events_commit_session_at` `(session_id, at)` where `kind = 'commit'`: a session's commits, for the change_author outcome labeller

There is deliberately no index on a sha column.

### `workspace.change_author_questions`

One row per change event whose author code could not prove and the `change_author` decision point is
asked about. The row is written in the statement that sets the event's `detail.author` to `unanswered`,
so the question outlives an outage of the model and a restart of mike. Added in migration
`20261231230800_change_author_unanswered.sql`. The machine that recorded the change asks, because it has the
checkout, and deletes its rows three days after the change (`change_record/watch/asker.rs`).

| Column | Type | Purpose |
|---|---|---|
| `change_event_id` | `BIGINT PRIMARY KEY` | FK → `workspace.change_events(id)` ON DELETE CASCADE |
| `machine_uuid` | `UUID NOT NULL` | FK → `projects.machines(machine_uuid)` ON DELETE CASCADE; the machine that asks |
| `edits_from` / `shells_from` | `TIMESTAMPTZ NOT NULL` | Where the windows for edit calls and for shell commands start |
| `changed_at` | `TIMESTAMPTZ NOT NULL` | When the change was seen; both windows end here |
| `ref_home` | `TEXT NULL` | Not written since 27 December 2026, when commits and pushes stopped being asked about |
| `tries` | `INTEGER NOT NULL` | How often the model gave this change no usable answer or was too slow; a model that cannot be reached does not count |
| `ask_after` | `TIMESTAMPTZ NOT NULL` | Not asked about before this time |
| `settled_at` | `TIMESTAMPTZ NULL` | When the author was stored, a session or nobody; NULL while the question is open |

**Indexes:** `idx_change_author_questions_machine_ask_after` `(machine_uuid, ask_after)`: the machine's due
questions, and the foreign key's own lookups.

### `workspace.change_author_history`

Added by `20270101002000_routing_evidence.sql`. How far a machine has read back through its own file
changes that code could not name, to keep those whose author is proven by a command's text as learning
examples (`change_record/watch/author_history.rs`). It reads from the newest to the oldest, once.

| Column | Type | Purpose |
|---|---|---|
| `machine_uuid` | `UUID PRIMARY KEY` | FK → `projects.machines(machine_uuid)` ON DELETE CASCADE |
| `before_id` | `BIGINT NOT NULL` | Changes with a smaller `workspace.change_events.id` are still to be read |
| `done_at` | `TIMESTAMPTZ NULL` | When nothing was left to read |

### `workspace.change_places`

For each session and checkout, the last change event the session was shown. "What changed since I last
looked" is the rows of `change_events` with a larger `id`.

| Column | Type | Purpose |
|---|---|---|
| `session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `checkout` | `TEXT NOT NULL` | The checkout |
| `last_event_id` | `BIGINT NOT NULL` | The newest event the session has been shown |
| `updated_at` | `TIMESTAMPTZ` | When the place last moved |

**Primary key:** `(session_id, checkout)`.

### `workspace.questions`

A question one session asked another, with a state. Added by migration
`20261006120000_workspace_questions.sql`, which only adds the table and its indexes. The
`ask` tool writes a row and mails the recipient once; `answer` and `decline` settle it
(`UPDATE ... WHERE state = 'open'`, so one settle wins and the asker is mailed once). It stays in the
recipient's `what_changed` view `standing` under `questions` until settled. A blocked question open for
five minutes is claimed by one statement that sets `escalated_at` and is mailed once to the fleet's
reference seat.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key; never leaves the store layer |
| `question_uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | UNIQUE. The id in mail and tool answers |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE; the asker's project |
| `run_id` | `TEXT NULL` | FK → `launch.runs(run_id)` ON DELETE SET NULL; the asker's fleet run, NULL outside a fleet |
| `asker_session_id` | `BIGINT NOT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE |
| `to_session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE CASCADE; the seat asked |
| `to_task` | `TEXT NULL` | The task the question was addressed to (`task:<id>`), kept as asked; CHECK that this or `to_session_id` is set |
| `about_note_uuid` | `UUID NULL` | FK → `workspace.session_notes(note_uuid)` ON DELETE SET NULL; the note (a brief part, a finding) the question is about |
| `question` | `TEXT NOT NULL` | The question, whole; CHECK not blank |
| `blocked` | `BOOLEAN NOT NULL DEFAULT false` | The asker cannot go on without the answer |
| `state` | `TEXT NOT NULL DEFAULT 'open'` | CHECK `IN ('open', 'answered', 'declined')`; `settled_at IS NULL` exactly when open; an open row has no answer |
| `answer` | `TEXT NULL` | The answer, or the reason for a decline |
| `settled_by_session_id` | `BIGINT NULL` | FK → `sessions.sessions(id)` ON DELETE SET NULL; anyone in the project may settle |
| `created_at` / `settled_at` / `escalated_at` | `TIMESTAMPTZ` | Asked, settled (NULL while open), and handed to the reference seat (NULL until then; the once-only mark) |

**Indexes:** `(to_session_id, state)` (a session's open questions), `(run_id, state)` (a run's open questions and the
escalation sweep), and one on each remaining foreign key (`project_id`, `asker_session_id`,
`settled_by_session_id` and `about_note_uuid`, the last two partial where not NULL).

---

---

## Domain: `launch`

Added in migrations `20260916000001_launch_domain.sql` and
`20260916030000_launch_launches_row_changed_trigger.sql` ([issue #257](https://github.com/temet-ai/mike-private/issues/257),
folding a standalone terminal-launcher process into mike as a native launch domain). Four
tables: `templates` (warm sessions `mike spawn fork` starts from), `runs` (a run id's shared
backend workspace/tab), `launches` (one row per launch attempt, whatever its outcome),
`backend_validations` (every live terminal-backend validation, whoever triggered it). Later
migrations added `fleets`, `told`, `run_records`, `fleet_events`, `tree_changes` (what changed in a
run's checkout), `tree_checks` (the project's check command, run once per tree state) and
`introductions` (seats that repeated another seat's slow command), all documented below. See
[`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md) for the CLI/MCP surface these tables back.

### `launch.templates`

One live row per template name; a re-warm (`mike spawn warm` under a name already in use)
supersedes the previous row by pointing it at the new one rather than rewriting it, so forks
already taken from the superseded template keep a `template_id` that still resolves.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `name` | `TEXT NOT NULL` | The discipline/name a fork resolves; unique only among live (non-superseded, non-closed) rows |
| `session_uuid` | `UUID NOT NULL` | The template session's own id, preassigned by the launcher; a fork passes it as `--resume <session_uuid> --fork-session` |
| `folder` | `TEXT NOT NULL` | |
| `backend` | `TEXT NOT NULL` | |
| `model` | `TEXT NULL` | |
| `agent` | `TEXT NULL` | |
| `claude_args` | `JSONB NOT NULL` | The complete claude argv the template was warmed with, in order — JSONB because it is an ordered argv, not a set of facts anything filters on. A fork prepends its own resume flags to exactly this list, and refuses a prefix change without an explicit opt-in |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `superseded_by` | `BIGINT NULL` | FK → `launch.templates(id)` ON DELETE SET NULL. The template that replaced this one under the same name; NULL while this row is the live template for its name |
| `closed_at` | `TIMESTAMPTZ NULL` | |

**Indexes:**
- `idx_launch_templates_live_name`: `name WHERE superseded_by IS NULL AND closed_at IS NULL` (BTree unique partial) — matches the fork lookup exactly: one live template per name
- `idx_launch_templates_superseded_by`: `superseded_by WHERE superseded_by IS NOT NULL` (BTree partial) — the self-referencing FK's own lookup and the `ON DELETE SET NULL` walk

### `launch.runs`

A run groups launches sharing a `--run <id>` into one tab of the project's workspace where the
backend can place them; the first launch carrying a run id creates the tab and records it here,
later launches under the same id split panes inside it.

| Column | Type | Purpose |
|---|---|---|
| `run_id` | `TEXT PRIMARY KEY` | |
| `backend` | `TEXT NOT NULL` | |
| `workspace_ref` | `TEXT NULL` | The backend's opaque handle for the workspace. NULL on a backend without workspace placement |
| `tab_ref` | `TEXT NULL` | The backend's opaque handle for the tab. NULL when the backend has no tab placement; the run still exists so `list`/`kill --run` can group by it |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `closed_at` | `TIMESTAMPTZ NULL` | |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` (`20261209110009_runs_project_id.sql`). The run's project; NULL for a run with only a path that names no single project |
| `location_uuid` | `UUID NULL` | FK → `projects.locations(location_uuid)` ON DELETE SET NULL. The checkout the run works in |

The `project_path` column and its reconcile trigger are gone (#664, `20261221100003_runs_drop_project_path.sql`). A project merge moves
`project_id`; a machine merge moves `location_uuid`. **Index:** `runs_project_id` on `project_id` (partial: not null).

### `launch.launches`

One row per launch attempt by mike's launcher, whatever the outcome. The row is written when
the attempt starts, updated as the backend reports the surface open, when the outcome is known,
and when the surface is closed. Never deleted — it is the record of what a session was told and
where it ran, including the full claude argv and the full brief text — never a slice, since the
brief is the one thing a launched session was told that a captured transcript can fail to show.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `session_uuid` | `UUID NULL` | Preassigned by the launcher so the roster and the channel check can find the session before its first request. NULL for a `--resume`/`--continue` launch without an explicit `--session-id` |
| `backend` | `TEXT NOT NULL` | CHECK `IN ('herdr', 'tmux', 'terminal', 'ghostty', 'none')` |
| `folder` | `TEXT NOT NULL` | |
| `repo_root` | `TEXT NULL` | |
| `worktree` | `BOOLEAN NOT NULL DEFAULT FALSE` | |
| `workspace_ref` / `tab_ref` / `surface_ref` / `pid` | `TEXT` / `TEXT` / `TEXT` / `INTEGER`, all `NULL` | Backend handles, opaque to mike (herdr workspace/pane ids, a tmux session name, a terminal's pid). Filled in once the backend reports the surface open. `surface_ref` is what `kill` uses to find the surface again |
| `run_id` | `TEXT NULL` | FK → `launch.runs(run_id)` ON DELETE SET NULL — a run going away must not erase the record that a session was launched |
| `seat` | `TEXT NULL` | |
| `template_id` | `BIGINT NULL` | FK → `launch.templates(id)` ON DELETE SET NULL |
| `model` / `agent` | `TEXT NULL` each | Promoted out of `claude_args` because these are what an operator lists by |
| `claude_args` | `JSONB NOT NULL DEFAULT '[]'` | The full claude argv after mike's own flags, in order — complete so a launch can be reproduced and a fork can compare prefixes |
| `prompt_present` | `BOOLEAN NOT NULL DEFAULT FALSE` | |
| `brief_mode` | `TEXT NULL` | CHECK `IN ('inline', 'file')`. How the brief reached claude; NULL when there was no brief |
| `brief_path` | `TEXT NULL` | |
| `brief_text` | `TEXT NULL` | The whole brief as handed to claude, with `{{session_id}}` already substituted. Never a slice |
| `requested_placement` / `actual_placement` / `split_direction` / `anchor_ref` | `TEXT NULL` each | Placement vocabulary is the backend's own (tab/panel/window and split directions differ per backend), so these stay open text rather than a CHECK that would have to know every backend |
| `remote_control` | `BOOLEAN NOT NULL DEFAULT TRUE` | |
| `proxy_env` | `BOOLEAN NOT NULL DEFAULT TRUE` | |
| `channel_check` | `TEXT NULL` | CHECK `IN ('found', 'timeout', 'db_unreachable', 'no_session_id', 'disabled')`. NULL until the wait for a Remote Control channel has run; `found` is the only pass |
| `channel_checked_at` | `TIMESTAMPTZ NULL` | |
| `opened` | `BOOLEAN NOT NULL DEFAULT FALSE` | |
| `delivered` | `BOOLEAN NULL` | Whether the brief was delivered to the surface. NULL means there was nothing to deliver, which is not the same as a failed delivery |
| `confirmed` | `BOOLEAN NOT NULL DEFAULT FALSE` | |
| `result` | `TEXT NOT NULL DEFAULT 'pending'` | CHECK `IN ('pending', 'success', 'unconfirmed', 'failed')` |
| `reason` | `TEXT NULL` | |
| `stderr_text` | `TEXT NULL` | Bounded capture of a failed backend call's stderr, at most 64 KiB — the only truncation this schema sanctions, since stderr is diagnostic noise of unbounded size, not inspection content |
| `stderr_truncated` | `BOOLEAN NOT NULL DEFAULT FALSE` | Whether more than 64 KiB was cut |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | |
| `opened_at` / `closed_at` | `TIMESTAMPTZ NULL` each | |
| `close_reason` | `TEXT NULL` | Why the row was closed. The launch reaper's `close_gone_launches` writes `session ended` (the session's registration was released after the launch was created), `process reaped` (the workspace reaper released it), `never started` (the launch never opened), `session never reached mike` (it opened but the session has no row, registration or request) or `session went quiet` (it opened and the session has no open registration and no activity in a day). Other closers write their own text |
| `close_process_exited` | `BOOLEAN NULL` | Whether the claude process had exited by the time the surface was closed. NULL when the backend could not tell. `close_gone_launches` sets it true when the registration was released or the launch never opened, and leaves it NULL for an opened launch with no registration |
| `identity` | `JSONB NULL` | Added in `20260920000003_launch_identity.sql`. Spawn-time identity handoff for the preassigned `session_uuid`: `{"name", "role", "instructions", "goal", "next_steps"}`, every key optional. Read once by workspace registration and applied to `sessions.session_goals`, never re-applied over a value the session has since declared for itself. One JSONB column rather than four text columns on an already forty-column table because nothing sorts, groups or searches launches by these — the only lookup is "the launch row for this session_uuid", already served by `idx_launch_launches_session_uuid` |

**Indexes:**
- `idx_launch_launches_session_uuid`: `session_uuid WHERE session_uuid IS NOT NULL` (BTree partial) — `kill --session` and the roster join
- `idx_launch_launches_run_created`: `(run_id, created_at) WHERE run_id IS NOT NULL` (BTree partial) — `list`/`kill --run`, and the run FK's own lookup
- `idx_launch_launches_template_id`: `template_id WHERE template_id IS NOT NULL` (BTree partial) — the template FK's lookup
- `idx_launch_launches_created_at`: `created_at DESC` (BTree) — newest launches first for `mike spawn list` and the Launches panel
- `idx_launch_launches_backend_open`: `(backend, closed_at) WHERE closed_at IS NULL` (BTree partial) — the live-launches-per-backend count behind the surface cap (`launch_warn_surfaces`/`launch_max_surfaces`)

**NOTIFY trigger:** `trg_launch_launches_row_changed` fires `mike.notify_row_changed_launch_launches()` on every insert/update/delete, publishing `{table: "launch_launches", id, session_id, op}` on `proxy.row_changed` — the same channel every other live-updating table uses to reach the SPA and any subscribed WebSocket client, since `POST /api/launches` returns before a launch's progress (opened, channel-checked, closed) is known.

**Added to `launch.launches` by `20261006130000_launch_sibling_wait.sql`:** `sibling_wait_seconds INTEGER NULL` (CHECK ≥ 0) and `waited_for_seat TEXT NULL`: how long a fork waited for a sibling fork of the same template to start first, and which seat it waited for. NULL when it did not wait.

### `launch.told`

Added in `20261006110000_fleet_told_ledger.sql`. mike's once-only record of the notices it sends a run by itself: one row per `(run_id, what)` (the primary key), with `told_at`. The fleet tick reads it before it mails, so a restart does not send a notice again.

### `launch.run_seats` (view)

Added in `20261120166700_run_seats_and_seat_sessions_touched.sql`. A fleet run's seats: one row per `(run_id, session)`, from the session's first seat launch in the run (`DISTINCT ON (run_id, session)` ordered by `created_at, id`; `status` launches and launches without a seat are not seats). Columns: `run_id`, `session_id` (`sessions.sessions.id`), `session_uuid`, `seat`, `kind` (`coordinator`, `observer`, `acceptance`, `template`, `reference` or `worker`, from the seat name) and `launched_at`. Readers filter on `run_id`, which the planner pushes below the `DISTINCT ON` into `idx_launch_launches_run_created`. Read by the run record's seat, mail, report, token, cargo-repeat and intervention statements (`fleet/run_record_sql/`).

### `launch.run_records`

Added in `20261006100000_fleet_run_records.sql`. One row per fleet, written once when the run closes by `launch::fleet::run_record::close_record` from set-based queries over `launch.launches`, `requests.requests`, `requests.tools`, `tools.uses` and `mailbox.messages`. `fleet_uuid` and `run_id` are unique, with FKs to `launch.fleets` and `launch.runs` (ON DELETE CASCADE); `project_id` references `projects.projects` (SET NULL) and is indexed. The measures are typed columns (`working_minutes`, `waiting_minutes`, `first_commit_median_minutes`, `report_to_verdict_median_minutes`, `worker_git_reads`, `git_reads_per_100_calls`, `cargo_commands`, `cargo_repeats_across_seats`, `questions_asked`, `questions_answered`, `forks`, `forks_waited`, and the counts beside them). `seats`, `mail_by_pair`, `tools_offered` and `tools_used` are JSONB display documents read whole by `GET /api/fleets/{fleet}/record`; nothing filters on them. `measure_version` names the queries.

**Added by `20261022000100_run_records_v3.sql`** (run record v3): the four numbers a run is scored on, as typed nullable columns, NULL on records written before v3: `time_to_done_minutes` (`double precision`, first seat launch to last seat close), `fault_minutes_total` (`double precision`, the sum of the parts in `score.fault_minutes`), `tokens_per_accepted_task` (`double precision`, every request's input, output, cache-read and cache-write tokens divided by the tasks that had a worker seat) and `manual_interventions_total` (`bigint`, operator turns typed into seats, hand-started seats and answered operator notes). `score` (`jsonb`) is the explanation document: the fault-minute parts, tokens by seat kind, the manual-intervention parts and the counts that explain them. It is read whole by `GET /api/fleets/{fleet}/record`; nothing filters on a field inside it.

### `launch.fleet_events`

Added in `20261022000000_launch_fleet_events.sql`. The append-only record of a fleet run: one row per thing that happened, never updated, so every state a fleet shows is a fold over a run's rows in `id` order. `id` is `BIGINT GENERATED ALWAYS AS IDENTITY` (PK); `run_id` is `TEXT NOT NULL`, FK → `launch.runs(run_id)` ON DELETE CASCADE; `task` (`TEXT NULL`) and `session_uuid` (`UUID NULL`) name what the event is about, both NULL for an event about the whole run; `kind` is `TEXT NOT NULL` with a CHECK listing the kinds in [`fleets/events.md`](fleets/events.md); `payload` is `JSONB NOT NULL DEFAULT '{}'`, decoded whole in Rust by kind, carrying ids, shas and mike's own short words (a reason, or in `commit_landed` how the commit was verified, `verified`), never captured text; `occurred_at` is `TIMESTAMPTZ NOT NULL DEFAULT now()`. Indexes: `(run_id, id)`, a partial `(run_id, task, kind) WHERE task IS NOT NULL`, and `(session_uuid, kind)` (`idx_fleet_events_session_kind`, `20261109130001`; a seat's events by kind, read by `memory.seat_memory`). Fleet 2's writers fill it, listed per task in [`fleets/events.md`](fleets/events.md) (the fold reads it for every shown state); the persistence calls are `append`, `since(run, after_id)`, `for_task(run, task)` and `commit_makers(shas)`, which finds a commit's maker by `payload ->> 'sha'` across runs.

### `memory.carried_lessons`

Added in the same migration, with the `carry` row of `memory.lesson_sources`. One row per session note marked `data.carry` that became a lesson candidate: `lesson_id` (PK, FK to `memory.lessons`, cascade), `project_id` (FK, cascade), `discipline`, `tag` (`carry:<slug of the title>`), `source_note_uuid` (unique) and the two counts, `runs_given` and `later_findings`, which only the two bridge tables move: `memory.carried_lesson_runs (lesson_id, run_id)` gets a row when a template is warmed with the lesson, and `memory.carried_lesson_findings (lesson_id, note_uuid)` when a later note carries its tag. Index `(project_id, discipline, tag)`.

### `memory.carried_lesson_runs`

Added in `20261006100000_fleet_run_records.sql`. One row per `(carried lesson, fleet run)` the lesson was
given to: `store/persistence/fleet/carry_sql/warm.sql` inserts a row for each unarchived `daily` or
`long_term` carried lesson of the fleet's project and requested disciplines when a template is warmed, and
increments `memory.carried_lessons.runs_given` once per new row.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT NOT NULL` | FK → `memory.carried_lessons(lesson_id)` ON DELETE CASCADE |
| `run_id` | `TEXT NOT NULL` | The fleet run; no FK to `launch.runs` |
| `given_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Primary key:** `(lesson_id, run_id)`.

---

### `memory.carried_lesson_findings`

Added in `20261006100000_fleet_run_records.sql`. One row per `(carried lesson, later session note)` whose
tag matched the lesson's `carry:<slug>` tag: `store/persistence/fleet/carry_sql/count_findings.sql` (and
`count_findings_discipline.sql`) inserts a row when a note other than the lesson's own source note, written
after the lesson, carries its tag, and increments `memory.carried_lessons.later_findings` once per new row.

| Column | Type | Purpose |
|---|---|---|
| `lesson_id` | `BIGINT NOT NULL` | FK → `memory.carried_lessons(lesson_id)` ON DELETE CASCADE |
| `note_uuid` | `UUID NOT NULL` | The later note; no FK to `workspace.session_notes` |
| `found_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Primary key:** `(lesson_id, note_uuid)`.

---



### `launch.backend_validations`

The newest row per backend is what setup and `/settings` show as the backend's last known
state; older rows are the history of when a backend stopped or started working.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `backend` | `TEXT NOT NULL` | |
| `passed` | `BOOLEAN NOT NULL` | |
| `version` | `TEXT NULL` | |
| `protocol` | `TEXT NULL` | |
| `checks` | `JSONB NOT NULL` | The sub-check report in run order — an array of `{name, passed, detail, remedy}`. Displayed whole; `passed` on the row is the queried verdict |
| `started_at` / `finished_at` | `TIMESTAMPTZ NOT NULL` each | |
| `source` | `TEXT NOT NULL` | CHECK `IN ('setup', 'doctor', 'settings', 'launch')` — what triggered the validation |

**Indexes:**
- `idx_launch_backend_validations_backend_finished`: `(backend, finished_at DESC)` (BTree) — "the latest validation for this backend" is the only read

**Registration:** the launcher registers a launched session on `workspace.session_registrations`
the moment the backend reports the surface open, under `registered_via = 'launcher'` (added to
that column's CHECK constraint by this same migration) — before the session's own first
captured request.

### `launch.fleets`

Added in `20260930000000_launch_fleets.sql`. A fleet definition and its progress: the seats,
agents, models and criteria an operator (or a session on their behalf) has described, whether
the checks pass, and which run the start launched. One row per fleet; `state` moves
`draft`, `ready`, `starting`, `running`, then `done` or `failed`, through `stopping`
(added by `20261014070100_fleet_stopping.sql`) while a stop fences new work and the launch's
managed command receipts settle. Read and written through
`store/persistence/fleet` (`insert_fleet`, `find_fleet`, `list_fleets`, `save_fleet_definition`,
`transition_fleet_state`), which also holds the two status reads over a fleet's run
(`fleet_seat_rows`, `fleet_note_rows`) — those read `launch.launches`, `sessions.*`,
`requests.*`, `responses.responses` and `workspace.session_notes` and add no columns to them.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key; never leaves the store layer |
| `fleet_uuid` | `UUID NOT NULL DEFAULT gen_random_uuid()` | UNIQUE. The external handle every route and command resolves by |
| `slug` | `TEXT NOT NULL` | A short name the operator types. Not unique: a slug resolves to the newest fleet carrying it |
| `state` | `TEXT NOT NULL DEFAULT 'draft'` | CHECK `IN ('draft', 'ready', 'starting', 'running', 'stopping', 'failed', 'done')` |
| `definition` | `JSONB NOT NULL DEFAULT '{}'` | The definition document. JSONB because the fleet code validates it whole in Rust and nothing filters or joins on a field inside it |
| `missing` | `JSONB NOT NULL DEFAULT '[]'` | The last check result, an array of `{item, problem}`; empty means every check passed. Replaced whole on each save |
| `run_id` | `TEXT NULL` | FK → `launch.runs(run_id)` ON DELETE SET NULL — a run going away must not erase the fleet that started it. NULL until the start names a run |
| `start_report` | `JSONB NULL` | One entry per seat the start launched. NULL until a start has run |
| `created_by` | `UUID NULL` | The session that created the fleet. Deliberately not a foreign key: that session may have no `sessions.sessions` row yet, and the fleet must outlive it |
| `created_at` / `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | `updated_at` is bumped on every write and is the compare value of `save_fleet_definition`: it writes only while `updated_at` still equals the value the writer read, so two writers cannot silently overwrite each other |
| `ready_at` / `started_at` / `finished_at` | `TIMESTAMPTZ NULL` each | Stamped by `transition_fleet_state` when the state becomes `ready`, `running`, and `failed` or `done`; replaced on each later entry to that state |
| `project_id` | `BIGINT NULL` | FK → `projects.projects(id)` (`20261209110008_fleets_project_id.sql`). The fleet's project; a fleet with only a path that names no single project belongs to no project |
| `location_uuid` | `UUID NULL` | FK → `projects.locations(location_uuid)` ON DELETE SET NULL. The fleet's checkout |

The `project_path` column, its reconcile trigger and its index are gone (#664, `20261221100002_fleets_drop_project_path.sql`). A project merge moves
`project_id`; a machine merge moves `location_uuid`. `mailbox.fleet_project_id(fleet_uuid)`, which a fleet's comms
thread uses to find its project, reads `project_id` first, then the project of the run's first launched session
(`20261221100000_fleet_project_id_by_id.sql`).

**Indexes:**
- `fleets_project_created`: `(project_id, created_at DESC)` (BTree, partial: `project_id` not null) — the per-project listing by id
- `idx_launch_fleets_slug_created`: `(slug, created_at DESC)` (BTree) — slug lookup, newest wins
- `idx_launch_fleets_run_id`: `run_id WHERE run_id IS NOT NULL` (BTree partial) — the run FK's own lookup and the `ON DELETE SET NULL` walk

---

### `launch.tree_changes`

Added by `20260930020000_launch_tree_changes.sql`. What changed in a fleet run's checkout, read
from the tree itself once a second while the run is running (`launch/fleet/watch.rs`, `git status
--porcelain=v2`): one row per path per observed change, with the blob hash of the new content. Who
made the change is worked out at read time from the seats' tool calls in flight at `seen_at`.
Written by `fleet/insert_tree_changes.sql`; read by `tree_changes_since.sql` and
`tree_changed_paths_since.sql` for `GET /api/fleets/{fleet}/changes` (`api/fleet/changes.rs`),
the fleet tree view (`api/fleet/tree.rs`) and the fleet tick's introductions, proposals, floor and
report proof (`launch/fleet/introduce.rs`, `propose_tick.rs`, `floor.rs`, `report_proof.rs`,
`reuse.rs`). `run_id` is a soft reference to `launch.runs(run_id)`: no FK.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `run_id` | `TEXT NOT NULL` | The fleet run (soft reference) |
| `path` | `TEXT NOT NULL` | Path relative to the checkout |
| `change` | `TEXT NOT NULL` | CHECK `IN ('added', 'modified', 'deleted')` |
| `content_sha` | `TEXT NULL` | Blob hash of the new content; NULL for a deletion |
| `seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_tree_changes_run_seen`: `(run_id, seen_at, id)` (BTree)
- `idx_tree_changes_run_path`: `(run_id, path, seen_at)` (BTree)

---

### `launch.tree_checks`

Added by `20261001010000_launch_tree_checks.sql`; `state_after` by
`20261001030000_tree_checks_state_after.sql`, `executing_at` by
`20261101130000_tree_check_executing_at.sql`. The project's declared check command, run by mike for
a fleet run once per state of the tree: `state` names the content of every file under the check's
declared paths, so a second seat asking at the same state gets this row instead of a second run.
The whole output is kept. Inserted by `launch/fleet/managed_command.rs`, then written and read through
`store/persistence/fleet/` (`find_tree_check`, `latest_tree_check`, `add_tree_check_asker`, `add_tree_check_told`,
`mark_tree_check_executing`, `finish_tree_check`, `abandon_expired_checks`, `abandon_unrun_check`,
`measured_tree_check_seconds`) by the fleet's check, gate and commit-verify paths
(`launch/fleet/check_run.rs`, `check_completion.rs`, `gate.rs`, `gate_queue.rs`,
`commit_verify.rs`, `managed_queue.rs`, `start_baseline.rs`) behind `POST /api/fleets/{fleet}/check`,
`/gate` and `/commit`, and by the run record. `run_id` is a soft reference to `launch.runs(run_id)`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `run_id` | `TEXT NOT NULL` | The fleet run (soft reference) |
| `state` | `TEXT NOT NULL` | Hash of the tree state the check was asked for |
| `command` | `TEXT NOT NULL` | The check command |
| `started_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the row was opened |
| `finished_at` | `TIMESTAMPTZ NULL` | |
| `exit_code` | `INTEGER NULL` | |
| `output` | `TEXT NOT NULL DEFAULT ''` | The whole output |
| `askers` | `TEXT[] NOT NULL DEFAULT '{}'` | The seats that asked for this state |
| `told` | `TEXT[] NOT NULL DEFAULT '{}'` | The seats mike mailed because their file failed it |
| `state_after` | `TEXT NULL` | The tree state when the check finished; when it differs from `state` the tree changed during the run, so the result belongs to neither state and is not served to a later asker |
| `executing_at` | `TIMESTAMPTZ NULL` | When the managed command's process actually started (`launch/fleet/managed_command.rs`); NULL while queued |
| `triage` | `TEXT NULL` | Added by `20261114190000_fleet_decisions.sql`. One line saying what a failed check needs (retry, fix the code, fix the environment) and why; computed once when the check completes and printed in the receipt |

**Indexes:**
- `idx_tree_checks_run_state`: `(run_id, state, id DESC)` (BTree)

---

### `launch.request_efforts`

Added by `20261114190000_fleet_decisions.sql`. One row per request a fleet seat made, for the measured split of effort into work, machinery and waiting. Written by `launch/fleet/decisions/effort.rs` on each fleet tick through `store/persistence/fleet/effort.rs`; summed by the run record and `get_fleet_record`.

| Column | Type | Purpose |
|---|---|---|
| `request_id` | `BIGINT PRIMARY KEY` | FK → `requests.requests(id)` ON DELETE CASCADE |
| `run_id` | `TEXT NOT NULL` | The fleet run (soft reference) |
| `seat` | `TEXT NOT NULL` | The seat that made the request |
| `session_id` | `BIGINT NOT NULL` | `sessions.sessions.id` of the seat (no FK) |
| `trigger` | `TEXT NOT NULL` | What started the turn: `operator`, `hook`, `mail`, `wakeup`, `tool_result`, `steering`; computed by code from the request |
| `label` | `TEXT NULL` | `work`, `machinery` or `waiting`; NULL until labelled |
| `decided_by` | `TEXT NULL` | `trigger` when the trigger decided the label, `jev` when the decision model did |
| `record_id` | `BIGINT NULL` | `decisions.records.id` of the decision that labelled it (no FK) |
| `created_at`, `labelled_at` | `TIMESTAMPTZ` | When the row was made and when it was labelled |

**Indexes:** `idx_request_efforts_run_seat` `(run_id, seat)`; `idx_request_efforts_unlabelled` `(run_id, request_id) WHERE label IS NULL`.

---

### `launch.conditions`

Added by `20261117060000_conditions.sql` (tether#40). One row per registered wait: a session says
what it waits for (`kind`, `spec`) and what mike does when it holds (`action`, `brief`), then ends
its turn. Owned by the fleet crate (`store/persistence/conditions/`); the `conditions` worker of
`machine_uuid` is the only writer after registration.

| Column | Type | Notes |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | PK |
| `condition_uuid` | `UUID NOT NULL UNIQUE DEFAULT gen_random_uuid()` | the id MCP tools and the API use |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `machine_uuid` | `UUID NOT NULL` | the machine whose worker evaluates and fires it; no FK |
| `created_by_session` | `UUID NULL` | the registering session (soft reference) |
| `project_id` | `BIGINT NULL` | FK to `projects.projects(id)` ON DELETE CASCADE; set from the session or `project` |
| `thread_slug` | `TEXT NULL` | work thread whose state is added to the delivered text; a project merge moves it with `project_id` and follows a thread the merge renamed |
| `kind` | `TEXT NOT NULL` | CHECK in `time`, `session_turn_ended`, `session_ended`, `fleet_event`, `sql` |
| `spec` | `JSONB NOT NULL DEFAULT '{}'` | the kind's parameters, decoded whole in Rust |
| `not_before` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | evaluated from here; earlier events do not count |
| `deadline` | `TIMESTAMPTZ NULL` | a passed deadline fires the action as missed |
| `check_every_secs` | `INTEGER NOT NULL DEFAULT 300` | CHECK `>= 60`; the interval between `sql` evaluations |
| `last_checked_at` | `TIMESTAMPTZ NULL` | stamped before each `sql` evaluation |
| `action` | `TEXT NOT NULL` | CHECK in `return`, `start`, `message` |
| `target_session` | `UUID NULL` | the session to return to or mail; defaults to `created_by_session` |
| `folder` | `TEXT NULL` | where a started session opens |
| `brief` | `TEXT NOT NULL` | CHECK `btrim(brief) <> ''` |
| `state` | `TEXT NOT NULL DEFAULT 'armed'` | CHECK in `armed`, `fired`, `missed`, `failed`, `cancelled` |
| `fired_at` | `TIMESTAMPTZ NULL` | |
| `outcome` | `JSONB NULL` | `via`, `launch_id`, `session`, `missed` |
| `attempts` | `INTEGER NOT NULL DEFAULT 0` | failed attempts; `failed` at four |
| `next_attempt_at` | `TIMESTAMPTZ NULL` | earliest retry after a failure (1, 5, 30 minutes) |
| `last_error` | `TEXT NULL` | |
| `last_verdict` | `TEXT NULL` | `words` kind: CHECK in `holds`, `not_yet`, `unsure`; the judge's last answer. Added by `20261231233500_condition_last_verdict.sql` |
| `last_verdict_reason` / `last_verdict_at` | `TEXT NULL` / `TIMESTAMPTZ NULL` | the one sentence that explains it, and when it was given |

Indexes: a partial `(machine_uuid, not_before) WHERE state = 'armed'` (`idx_conditions_machine_armed`,
the worker's read), a partial `(thread_slug) WHERE thread_slug IS NOT NULL`
(`idx_conditions_thread`) and `(created_by_session)` (`idx_conditions_created_by_session`).

### `launch.introductions`

Added by `20261001020000_launch_introductions.sql`. One row per slow command a fleet seat ran after
another seat of the same run had already run the same command: `again_use_id` is the repeat,
`first_use_id` the earlier run (both `tools.uses.id`, soft references). mike mails the coordinator
once per row so it can put the two seats in touch; the row is what keeps that to once. Written by
`launch/fleet/introduce.rs` (`fleet/record_introductions.sql`, `ON CONFLICT DO NOTHING`); a row
whose mail could not be queued is deleted again (`told_sql/release_introduction.sql`) so the
notice is retried, and `told_sql/recorded_introductions.sql` filters repeats already told.

| Column | Type | Purpose |
|---|---|---|
| `again_use_id` | `BIGINT` | Primary key; the repeat's `tools.uses.id` (soft reference) |
| `run_id` | `TEXT NOT NULL` | The fleet run (soft reference to `launch.runs`) |
| `first_use_id` | `BIGINT NOT NULL` | The earlier run's `tools.uses.id` (soft reference) |
| `told_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:**
- `idx_introductions_run`: `(run_id, told_at)` (BTree)

---

### `memory.seat_sessions_touched(p_launch_after bigint, p_event_after bigint, p_turn_after timestamptz)`

Added in `20261120166700_run_seats_and_seat_sessions_touched.sql`. A read-only SQL function returning `session_uuid`: the launched sessions with a project whose seat memory may have changed since a refresh's marks. A session counts when it has a launch above `p_launch_after`, a fleet event above `p_event_after` (its own or its run's), or a turn closed or a turn fact built after `p_turn_after`; every session of a counted session's runs counts with it. A NULL `p_launch_after` returns every launched session with a project. A function and not a view because the marks reach inside each arm of the change feed; it is a single `SELECT`, so the planner inlines it. Read by `seat_memory/refresh.sql`, which passes the result to `memory.seat_memory(uuid[])`.

### `memory.seat_memory(p_project_id bigint)`

Added in `20261109130000_seat_memory_function.sql`. A read-only SQL function, not a table: the allow-listed
fleet-seat material of one project, for the search seat tier. Machine-opened operator turns are left out of
every operator-facing reader, so seat work reaches search only through this function. It returns one row per
included item, each labelled with `author` (`coordinator`, `seat`, `peer`, `subagent`), the run, seat and task, and
`report_filed` / `verdict_accepted` flags, and the reader must frame the text as data and not as something the
operator said. A function and not a view because every read is for one project: the seat set is narrowed to the
project first, and a view over all projects could not push a project filter below its window functions (about
530 ms per read against a 50 ms budget; the function takes about 47 ms for the largest project).

`memory.seat_memory(p_session_uuids uuid[])` (`20261120120000_seat_memory_by_session.sql`) holds the body
and narrows the seat set to the given launched sessions; the project form passes the project's launched
sessions to it, so both return the same rows. Pass every session of a run together: brief dedupe, Stop-hook
feedback collapse and verdicts are per run.

| Column | Type | Purpose |
|---|---|---|
| `item_kind` | `TEXT` | `seat_brief`, `workflow_brief`, `seat_report`, `seat_mail`, `peer_message`, `seat_goal_feedback` or `seat_thread_entry` |
| `project_id`, `session_id`, `session_uuid` | `BIGINT`, `BIGINT`, `UUID` | The project and the seat session the item belongs to |
| `run_id`, `seat`, `task` | `TEXT` | The fleet run, seat name and task; NULL for a `workflow_brief` |
| `author` | `TEXT` | Who wrote the text |
| `from_session`, `from_role` | `UUID`, `TEXT` | Mail kinds only: the sender's session and role (the channel tag's `from_role`, else the seat the sender was launched as); NULL elsewhere and when the sender is unknown |
| `at`, `text`, `source_ref` | `TIMESTAMPTZ`, `TEXT`, `TEXT` | When, the full text, and a stable reference (`launch:<id>`, `turn:<id>`, `note:<uuid>`, `mail:<uuid>`, `entry:<id>`) |
| `repeat_count` | `INTEGER` | How many near-identical rows collapsed into this one |
| `report_filed` | `BOOLEAN` | The item's own seat session filed a report |
| `verdict_accepted` | `BOOLEAN` | Every criterion's latest `verdict_recorded` for the (run, task) passed; false without a task or verdict |

Gates: the seat's run has a `report_filed` event, the launch did not fail, a template seat counts only when it
filed its own report, and observer seats and synthetic sessions are out. Empty turns, task notifications, loop
wakeups, tool-loaded, probes, compaction and observer mail are not memory and are left out. It reads
`launch.fleet_events` through `idx_fleet_events_session_kind` and `work.thread_log` through
`idx_work_thread_log_session_uuid`.

---




## Domain: `work`

Added by `20260903000002_work_threads.sql` ([issue #243](https://github.com/temet-ai/mike-private/issues/243),
moving worklog thread state out of `artifacts/threads/*/worklog.md` and the session-start hook that
pasted it into every session) and extended by `20261022120000_work_threads_direct_write.sql`
([issue #67](https://github.com/temet-ai/mike/issues/67): a thread lives in mike's database, not
in a file, so it can be created, checkpointed and given entries directly). Seven tables: `threads`
(identity and metadata), `thread_state` (the present tense, one row per thread, replaced whole on
every checkpoint), `thread_acceptance_criteria`, `thread_log` (append-only history),
`thread_sessions` (which sessions worked which thread), `thread_dependencies` and `thread_cards`
(the memory-keeper card rendered from the others). Not to be confused
with `mailbox.threads`, a conversation between sessions. Surfaced by `GET`/`POST /api/work-threads`
(`work_thread_list`, `work_thread_checkpoint`), `GET`/`PATCH /api/work-threads/{slug}`
(`work_thread_get`) and `POST /api/work-threads/{slug}/entries` (`work_thread_add_entry`); persistence in `store/persistence/work_threads/`
(`import.rs`, `meta.rs`, `checkpoint.rs`, `lock.rs`, `reads.rs`, `criteria.rs`). Project knowledge
read and search (`project_knowledge/read.sql`, `search.sql`) include a project's threads.
Session references (`last_session_uuid`, `thread_log.session_uuid`, `thread_sessions.session_uuid`)
are deliberately soft, so a thread's history survives session rows being aged out.

### `work.threads`

One row per work thread: identity and metadata, parsed from a worklog by the import or created
directly. `source_path`/`parsed_at`/`parse_error` record ingestion honesty: a worklog that fails to
parse still gets a row rather than vanishing. `project_merge.rs` moves threads when projects merge.
When sessions move to another project (`project_state/replace.rs`), `work.threads_follow_sessions` takes
their threads along (`20261231229000`). A thread goes where the last of its sessions below its project's
folder works, if none of its sessions works in that project any more, at least half of those with a folder
work below it, and the thread is older than the location it goes to. A younger one stays, because it may
have been written for the project above on purpose; that also leaves one behind whose session came late to
a location that was there before. One a waiting condition names stays too.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `project_id` | `BIGINT NOT NULL` | FK → `projects.projects(id)` ON DELETE CASCADE |
| `slug` | `TEXT NOT NULL` | The thread's name in routes and tools; unique per project; CHECK not blank. A project merge moves a thread whose slug the surviving project already uses as `<slug>-merged-<id>` (`project_merge.rs`), one that follows its sessions as `<slug>-moved-<id>` |
| `title` | `TEXT NULL` | |
| `status` | `TEXT NULL` | CHECK `IN ('active', 'implementing', 'review', 'parked', 'done')` (`20261111170900` mapped `complete` to `done` and `in-progress` to `implementing`; the import maps them the same way) |
| `branch` | `TEXT NULL` | |
| `worktree` | `TEXT NULL` | Path of the thread's git worktree, relative to the project root |
| `last_session_uuid` | `UUID NULL` | Soft reference to `sessions.sessions.session_uuid` |
| `source_path` | `TEXT NULL` | The worklog file an import read the thread from; NULL for a thread created in mike (NOT NULL dropped by `20261022120000`) |
| `parsed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `parse_error` | `TEXT NULL` | Non-NULL when the worklog was read but its fields could not be fully extracted |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `goal` | `TEXT NULL` | What the thread is for, in a sentence or two; not part of the replaced-whole state (`20261022120000`) |
| `search_tsv` | `TSVECTOR GENERATED ALWAYS AS (to_tsvector('english', title \|\| E'\n' \|\| slug \|\| E'\n' \|\| goal)) STORED` | Each part wrapped in `COALESCE(.., '')`; read by `project_knowledge/search.sql` with the state's vector, so the search no longer builds the thread text on every call (`20261110110000_knowledge_search_stored_text.sql`) |

**Constraints:**
- `threads_slug_not_blank`: `length(trim(slug)) > 0`
- `threads_status_check`: the status list above (narrowed by `20261111170900`, which also removed the `Thread: ` label from titles)
- `threads_has_title_or_error`: `title IS NOT NULL OR parse_error IS NOT NULL`
- `threads_project_slug_uniq`: UNIQUE `(project_id, slug)`

**Indexes:**
- `idx_work_threads_project_updated`: `(project_id, updated_at DESC)` (BTree) — a project's threads, newest first; also the `project_id` FK index

---

### `work.thread_state`

The present tense for one thread, REPLACED whole on every checkpoint (`work_threads/checkpoint.rs`)
and never appended to; the state it replaces moves to `work.thread_log` first as a
`state-replaced` entry. `thread_id` is the primary key, so one row per thread is a structural fact.
`tldr` is the injected unit and is length-bounded on purpose: the hook this replaces died of
unbounded accumulation. Its text is embedded with its thread as the knowledge kind `work_thread`
(`memory.knowledge_body_work_thread_v`); the table holds no vector of its own.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT` | Primary key; FK → `work.threads(id)` ON DELETE CASCADE |
| `where_we_are` | `TEXT NOT NULL DEFAULT ''` | |
| `next_up` | `TEXT NOT NULL DEFAULT ''` | |
| `blockers` | `TEXT NOT NULL DEFAULT ''` | |
| `open_questions` | `TEXT NOT NULL DEFAULT ''` | |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `tldr` | `TEXT NOT NULL DEFAULT ''` | The short summary a session reads to decide whether the thread is its business; CHECK `length(tldr) <= 600` |
| `source_updated_at` | `TIMESTAMPTZ NULL` | Always NULL now: every writer clears it |
| `decisions` | `TEXT NOT NULL DEFAULT ''` | Decisions in force, replaced whole like the other fields (`20261022120000`) |
| `files` | `TEXT[] NOT NULL DEFAULT '{}'` | Files the next session must read, relative to the project root (`20261022120000`) |
| `search_tsv` | `TSVECTOR GENERATED ALWAYS AS (to_tsvector('english', tldr \|\| E'\n' \|\| where_we_are \|\| E'\n' \|\| next_up \|\| E'\n' \|\| blockers \|\| E'\n' \|\| open_questions \|\| E'\n' \|\| decisions)) STORED` | Each part wrapped in `COALESCE(.., '')`; read by `project_knowledge/search.sql` together with `work.threads.search_tsv` (`20261110110000_knowledge_search_stored_text.sql`) |

**Constraints:**
- `thread_state_tldr_bounded`: `length(tldr) <= 600`

---

### `work.thread_acceptance_criteria`

The parsed `<acceptance-criteria>` block of a thread, one row per thread. Its text is embedded with
its thread as the knowledge kind `work_thread`. Read with its thread (`work_threads/reads.rs`) and by project knowledge
(`project_knowledge/read.sql`). Written by `work_threads/meta.rs` and the
import. `20261111170900_work_threads_cleanup.sql` copied every row of the retired
`steering.thread_acceptance_criteria` whose slug names exactly one thread with no criteria here.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT` | Primary key; FK → `work.threads(id)` ON DELETE CASCADE |
| `criteria_text` | `TEXT NULL` | |
| `source_path` | `TEXT NULL` | The worklog the criteria were read from; NULL for a thread created in mike (NOT NULL dropped by `20261022120000`) |
| `parsed_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `parse_error` | `TEXT NULL` | Non-NULL when the worklog was read but no acceptance-criteria block could be extracted |

**Constraints:**
- `thread_acceptance_criteria_has_text_or_error`: `criteria_text IS NOT NULL OR parse_error IS NOT NULL`

---

### `work.thread_log`

Append-only history for a thread: never edited or bulk-replaced. Sessions write `checkpoint`,
`decision`, `finding`, `brief`, `handoff` and `note` entries (`work_thread_add_entry`,
`work_threads/lock.rs`); a checkpoint writes a `state-replaced` entry holding the old state fields
in `data`. A checkpoint or a `PATCH /api/work-threads/{slug}` that changes the title, goal, status,
branch, worktree, dependencies or acceptance criteria writes one more, holding the values it
replaced (`work_threads/replaced_meta.rs`). `ord` is the per-thread sequence, 1..n — a direct write takes `max(ord) + 1` while
holding the thread row lock, and an import uses the entry's position in the worklog's
"## Session log" section as its `ON CONFLICT` key.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY` | Primary key |
| `thread_id` | `BIGINT NOT NULL` | FK → `work.threads(id)` ON DELETE CASCADE |
| `ord` | `INTEGER NOT NULL` | 1-based position within the thread; CHECK `>= 1` |
| `entry_date` | `DATE NOT NULL DEFAULT current_date` | When the checkpoint happened (default added by `20261022120000`) |
| `session_uuid` | `UUID NULL` | Soft reference to `sessions.sessions.session_uuid`; NULL for an entry that names no session |
| `commit_sha` | `TEXT NULL` | Display metadata only, never indexed |
| `summary` | `TEXT NOT NULL` | The entry's first line; CHECK not blank |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the row was written, distinct from `entry_date` |
| `kind` | `TEXT NOT NULL DEFAULT 'checkpoint'` | CHECK `IN ('checkpoint', 'decision', 'finding', 'brief', 'handoff', 'note', 'state-replaced')` (`20261022120000`) |
| `body` | `TEXT NOT NULL DEFAULT ''` | The entry in full (`20261022120000`) |
| `data` | `JSONB NULL` | Structured payload: a `state-replaced` entry carries the old state fields, or the title, goal, status, branch, worktree, dependencies and acceptance criteria that were replaced; an imported worklog carries `{"imported_from": path}` (`20261022120000`) |

**Constraints:**
- `thread_log_ord_positive`: `ord >= 1`
- `thread_log_summary_not_blank`: `length(trim(summary)) > 0`
- `thread_log_thread_ord_uniq`: UNIQUE `(thread_id, ord)`
- `thread_log_kind_check`: the kind list above

**Indexes:**
- `idx_work_thread_log_thread_newest`: `(thread_id, entry_date DESC, ord DESC)` (BTree) — one thread's log, newest first
- `idx_work_thread_log_session_uuid`: `(session_uuid) WHERE session_uuid IS NOT NULL` (BTree, `20261109130002`) — the entries one session wrote, read by `memory.seat_memory`

---

### `work.thread_sessions`

The corpus edge: which sessions worked which thread, many-to-many. A new session is given a TLDR
plus these links rather than the accumulated text, and follows a link to that session's overview
when it needs the detail. Written by `work_threads/lock.rs` on every write a
session makes to a thread, and by the import.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT NOT NULL` | FK → `work.threads(id)` ON DELETE CASCADE |
| `session_uuid` | `UUID NOT NULL` | Soft reference to `sessions.sessions.session_uuid` |
| `contribution` | `TEXT NOT NULL DEFAULT ''` | One line on what the session did for the thread; CHECK `length(contribution) <= 300` |
| `first_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |
| `last_seen_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- PRIMARY KEY `(thread_id, session_uuid)`
- `thread_sessions_contribution_bounded`: `length(contribution) <= 300`

**Indexes:**
- `idx_work_thread_sessions_recent`: `(thread_id, last_seen_at DESC)` (BTree) — which sessions worked this thread, most recent first
- `idx_work_thread_sessions_by_session`: `session_uuid` (BTree) — which threads did this session work

---

### `work.thread_dependencies`

Added by `20261022120000_work_threads_direct_write.sql`. Thread `thread_id` cannot finish before
thread `depends_on_thread_id`; both threads belong to the same project and the persistence layer
(`work_threads/meta.rs`) resolves the dependency by slug, so it survives a rename of the file that
used to name it.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT NOT NULL` | FK → `work.threads(id)` ON DELETE CASCADE |
| `depends_on_thread_id` | `BIGINT NOT NULL` | FK → `work.threads(id)` ON DELETE CASCADE |
| `created_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Constraints:**
- PRIMARY KEY `(thread_id, depends_on_thread_id)`
- `thread_dependencies_no_self_reference`: `thread_id <> depends_on_thread_id`

**Indexes:**
- `idx_work_thread_dependencies_depends_on`: `depends_on_thread_id` (BTree)

---

### `work.thread_cards`

Added in `20261109170000_thread_cards.sql`. One rendered card per work thread: where it stands, what is
next, blockers, open questions, decisions in force, the newest handoff, decisions since it (log entries and
decision or finding notes tagged `thread:<slug>`), open dossier promises and unmet asks of the thread's
sessions from the last 14 days, each item with a reference token (`thread:`, `entry:`, `note:`,
`promise:`, `turn:`). Derived data, written only by the memory-keeper card worker
(`memory_keeper/worker.rs`, `store/persistence/work_threads/cards/`): the content upsert changes a row only
when `content_hash` differs, then a second statement advances `source_max_at`. Safe to delete; the next pass
rebuilds it.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT PRIMARY KEY` | FK → `work.threads(id)` ON DELETE CASCADE |
| `card` | `JSONB NOT NULL` | The card as structured sections, in text order |
| `text` | `TEXT NOT NULL` | The rendered card; CHECK `octet_length(text) <= 1500`. Its header names the checkpoint date |
| `stale_text` | `TEXT NULL` | `20261227100001`: the card supplied once its checkpoint is more than a day old: no Where we are or Next up, and a line `State is from <date>: read work_thread_get <slug> and checkpoint before acting on it`; CHECK `octet_length(stale_text) <= 1500`; NULL until the card is rebuilt |
| `content_hash` | `TEXT NOT NULL` | sha256 of `text`, hex; not indexed |
| `refs` | `JSONB NOT NULL` | Array of the reference tokens the text carries |
| `source_max_at` | `TIMESTAMPTZ NOT NULL` | Newest source change the card was built against; advanced on every rebuild |
| `built_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the content last changed |

**Constraints:**
- `thread_cards_text_bounded`: `octet_length(text) <= 1500`
- `thread_cards_stale_text_bounded`: `octet_length(stale_text) <= 1500`

**Triggers:** `trg_thread_cards_change_generation`/`_upd` bump the `thread_cards` row of
`memory.change_generations` when the content (`stale_text` included) changes.

### `work.thread_card_candidates`

Added in `20261109190000_thread_card_candidates.sql`. The reranked candidates for a thread's card: lessons,
thread entries, session notes and operator turns of the thread's project that the reranker judged closest
to the thread's title, goal and latest checkpoint. Written by the `rerank_nightly` worker
(`rerank_nightly/candidates.rs`, `store/persistence/work_threads/candidates.rs`): one transaction per
thread deletes the thread's rows and inserts the new top 10 with `UNNEST ... WITH ORDINALITY`. Read by the
memory-keeper card worker (`store/persistence/work_threads/cards/related.rs`), which keeps the best three
that are still live and renders them as the card's `Related` section. Derived data: safe to delete.

| Column | Type | Purpose |
|---|---|---|
| `thread_id` | `BIGINT NOT NULL` | FK → `work.threads(id)` ON DELETE CASCADE |
| `rank` | `INT NOT NULL` | 1 for the highest reranker score; primary key with `thread_id` |
| `ref` | `TEXT NOT NULL` | `lesson:<uuid>`, `entry:<thread_log id>`, `note:<uuid>` or `turn:<id>` |
| `kind` | `TEXT NOT NULL` | The prefix of `ref`: `lesson`, `entry`, `note` or `turn` |
| `score` | `REAL NOT NULL` | Reranker relevance to the thread's query text |
| `built_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | When the nightly pass last wrote or re-checked the thread's rows; an equal result updates it without touching the rows, and `threads_due_for_card_candidates` reads it to decide which threads to rebuild |

**Triggers:** `trg_thread_card_candidates_card_sources` (statement level, insert and delete) bumps the
`thread_card_sources` row of `memory.change_generations`; `thread_cards_behind_their_threads` counts the
newest `built_at` as a source change, so the card is rebuilt. The table never writes `work.thread_cards`.

---

## Domain: `config`

Added in migrations `20260615000003_feature_toggles.sql` and `20260616000002_config_settings.sql`. Holds
global, non-session-scoped operator configuration — the runtime source of truth behind `/settings`.

### `config.feature_toggles`

One row per named feature toggle. The key space is closed in code, not in the table: until migration
`20261112160000_config_feature_toggles_open_keys.sql` a CHECK constraint listed every key and each new
toggle needed a migration to widen it. Now `FeatureToggleService::set_with_source` refuses any key that is
not in `TOGGLE_META`, and a row whose key the code does not know is skipped when the overlay loads, so a new
toggle needs no migration. `crates/mike-base/src/feature_toggles/` (`TOGGLE_META`) is the authoritative list of toggle keys, and each
toggle's code default is documented in [`FEATURES.md`](FEATURES.md). Every toggle that rewrites
traffic or sends captured text off the machine defaults off. The column default is still `TRUE`, so a stored row is
what actually decides, and migration `20260917000002_fresh_install_defaults_off.sql` turns the
mutation and egress toggles off on a database that has captured no requests yet.

| Column | Type | Purpose |
|---|---|---|
| `key` | `TEXT PRIMARY KEY` | Toggle name; validated against `TOGGLE_META` by the service |
| `enabled` | `BOOLEAN NOT NULL DEFAULT TRUE` | Whether the feature is currently active |
| `operator_set` | `BOOLEAN NOT NULL DEFAULT FALSE` | Whether an operator chose this value, as opposed to it being a migration seed |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Last time the toggle was written; drives the settings UI's "last changed" display |

**Indexes:** none beyond the PK — the table has ≤10 rows and is read at startup and on every settings-page load.

`trg_feature_toggles_in_force_generation`/`_upd` (#629) bump the `settings_in_force` row of `memory.change_generations` when a row is added or removed or `enabled` or `operator_set` changes.

Migration `20261124160000_remove_compression_toggles.sql` deletes the `file_read_compression` and `shell_output_compression` rows. `trg_feature_toggles_change_log` records the delete in `config.change_log`.

The `decisions` key is the master switch of the decisions layer (`crates/mike-base/src/feature_toggles/meta.rs`: scope global, applies immediately). It needs no migration and no seeded row. Its code default is off, because the questions carry captured text to the model at `local_answers.url`, which may be another machine of the operator's. The per-point modes are `config.settings` keys (`decisions.<point>.mode`), not toggles.

Migration `20260929000001_improvement_schema.sql` (JC21) adds `judge_lessons` to the closed key
set (the lesson proposer, `crates/mike-lessons/src/lesson_proposer/`). It sends captured turn text to an
LLM, so `agent-behavior-and-data.md` requires the code default off; the migration inserts
`(judge_lessons, false, false)` rather than any "on for this install" value a deploy records —
that flip is a deploy-time operator action through `/settings`, logged by the trigger below like
every other toggle write, never hardcoded into a migration.

---

### `config.settings`

Open-keyspace companion to `feature_toggles`: the expanded operator-tunable `ProxyConfig` surface exposed by
`/settings`. No CHECK constraint on `key` — the set of tunable settings grows over time and is validated
Rust-side against a compile-time `SETTINGS_META` registry instead of in the DB. No seed rows: an absent key
falls back to the compiled `ProxyConfig` default; writing a row overrides it; deleting the row restores the
default.

Migration `20261124160100_remove_compression_settings.sql` deletes every row whose key starts with `file_read_compression.`, `shell_output_compression.`, `compress.` or `compressor_loop.`. `trg_settings_change_log` records the delete in `config.change_log`. `compression_dedup.enabled` is untouched.

| Column | Type | Purpose |
|---|---|---|
| `key` | `TEXT PRIMARY KEY` | Dotted config path, e.g. `steerer.request_timeout_secs` |
| `value` | `JSONB NOT NULL` | JSON-encoded override (Bool/Int/Float/String/StringList/Enum kinds) |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Last time this setting was written |

**Indexes:** none beyond the PK — point lookups only, table stays small (~50 rows).

`trg_settings_in_force_generation`/`_upd` (#629) bump the `settings_in_force` row of `memory.change_generations` when a row is added or removed or its value changes; `config.machine_settings` has the same pair. A machine's `config.machine_settings` row wins over the shared row (`state.settings_in_force`).

---

### `config.change_log`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `changed_at` | timestamptz NOT NULL DEFAULT now() |
| `xact_id` | xid8 NOT NULL DEFAULT pg_current_xact_id() |
| `subject_kind` | text NOT NULL CHECK (subject_kind IN ('setting', 'toggle', 'steerer', 'build', 'promotion')) |
| `subject_key` | text NOT NULL |
| `op` | text NOT NULL CHECK (op IN ('insert', 'update', 'delete', 'soft_delete', 'restore', 'observe')) |
| `old_value` | jsonb |
| `new_value` | jsonb |
| `redacted` | boolean NOT NULL DEFAULT false |
| `via` | text NOT NULL CHECK (via IN ('spa', 'api', 'startup', 'migration', 'promotion', 'mike', 'sql')) |
| `actor` | text |
| `request_id` | text |
| `build_sha` | text |
| `db_user` | text NOT NULL DEFAULT current_user |
| `application_name` | text |
| `detail` | jsonb NOT NULL DEFAULT '{}'::jsonb |

`subject_kind` has since been widened past this table's original set: `guard_threshold` and
`directive_decision` by `20260925000801_change_log_calibration.sql` (JC18), and `lesson_decision`
by `20260929000001_improvement_schema.sql` (JC21) — an approve or reject of a lesson candidate,
written by `store/persistence/lessons/proposals.rs` through `config.append_change` with
`subject_key` the lesson's `id` as text. `via` gained `mcp`, `cli` and `calibration` the same way;
the CHECK definitions above are as originally migrated, not the live constraint — read the
migration for the current set, per this file's own scope note.

## Evaluation metrics (`eval` schema, JC08)

Migration `20260924230000_eval_rates_alarms.sql`. Local SQL only; nothing here calls an LLM.

- **`eval.rollups`**: one committed daily rollup per `(for_day, sql_version)`; the UNIQUE constraint is the exactly-once claim (`INSERT ... ON CONFLICT DO NOTHING RETURNING id` opens the rollup transaction). `mode` is `scheduled`, `backfill` or `manual`; `labels_as_of` is the label instant the families read.
- **`eval.rates`**: append-only metric rows, each k of n over a stated `population`, window (`window_start`, `window_end`, `window_days`), `role`, bundle (`bundle_id`, or `bundle_label` = `legacy:<model>:<rubric>` for verdicts written before bundles), `axis`/`class`, label slice (`label_tier`, `label_split`, `label_source`, never pooled), optional `dimension`/`dimension_value` and steerer fields, with `value`, the Wilson interval (`ci_low`, `ci_high`), `weighted`/`n_effective` for Horvitz-Thompson weighted slices, and `detail`. Families: `accuracy` (precision and recall per `eval.class_map` row), `label_mix` (stored label shares, current 7 days against the 28 before, plus the corrected share on replied real turns), `base_rate` (30 and 90 days, dev labels and production), `steer_calibration` (fire rate from `steering.evaluations`, fire precision from intervention labels). No foreign keys on `bundle_id`, `project_id`, `steerer_id`.

`action_effect` (JC21, "judgement at work") is a fifth family, added by migration `20260929000001_improvement_schema.sql` widening both the bare `family` CHECK and the `family`+`metric` pairing CHECK (`eval_rates_family_metric`, itself widened by `20260925000801_change_log_calibration.sql`) with `(family = 'action_effect' AND metric = 'share')`. One row per `(lesson, population)`: `dimension = 'lesson'` with `dimension_value` the lesson id (text) and `population` `before`/`after` split at the lesson's promotion-to-daily moment (`config.change_log` where `subject_kind = 'lesson_decision'` and `new_value ->> 'stage' = 'daily'`, or the lesson's own `created_at` for a directive-sourced lesson that starts at stage `daily`), each side a `EFFECT_WINDOW_DAYS` (14) window. Rows with `dimension = 'guard_question'` are history. Written by `PersistHandle::write_action_effect_rows` (`store/persistence/improvement/effect.rs`), called by `crates/mike/src/config/subcommands/eval/rollup_improvement.rs` against an `eval.rollups` row claimed under its own `sql_version` (`action-effect-v2`, `current_or_claimed_action_effect_rollup_id`) so it never collides with the daily family rollup. The read model (`store/persistence/improvement/actions.rs`, `interval.rs`) lists lessons with the rows of the newest finished `ACTION_EFFECT_SQL_VERSION` rollup, reads one lesson (`lesson_action_by_id.sql`, which also serves archived lessons) from its latest row in any rollup, and reports `not_enough_data` below `READ_POINT_N` (20) per side, else a Newcombe interval for the population-pair difference — each side's own Wilson bound, combined per Newcombe (1998); `interval.rs` unit-tests the arithmetic against hand-verified cases with no DB.
- **`eval.alarms`**: episodes, one open per `(kind, subject)` (partial unique index `uq_eval_alarms_open`), extended while firing and cleared after three quiet evaluations; a later firing opens a new row. Kinds: `label_mix_shift`, `label_band`, `unjudged_backlog`, `judge_stalled`, `budget_refusals`, `change_without_gate`, `gold_label_by_agent`, `embedding_drift`, `judge_call_loop`, `steer_question_demoted` (a steerer switched off by its reply labels), `shadow_disagreement`, `metric_drop`. The CHECK also accepts `steer_question_eligible`, `steer_holdback_harm` and `steer_wrong_wake_ceiling`, which only history rows carry. `acknowledged_at` and `ack_note` are the operator's and do not clear the episode.
- **`eval.class_map`**: which production class is scored against which label value (three legacy rows; `20260924230100_class_map_two_axis.sql` adds the eleven reaction and delivery rows).
- **`eval.turn_population_v`**: closed turns with `is_real` (JC02 operator session and genuine prompt, no agent-id start request, not in `eval.population_exclusions`), `is_replied`, `next_state`, `ended_on`, `close_cause`, the outcome's `bundle_id`/`bundle_label` and `writer_role`.
- **`eval.is_excluded(session, turn)`** (`20261231236800`, #718): whether `eval.population_exclusions` keeps this turn out, by an exclusion of its whole session or of the turn itself. A withdrawn exclusion does not count. Read where lesson receipts teach a fit, retire a lesson or are compared by draw; the receipts themselves are still written.
- **`eval.has_seen_excluded(session, by_request, by_time, already_known)`** (`20270101013350`, `20270101014200`, #717): whether something that `eval.population_exclusions` leaves out had reached this session by that request or time: the session itself, one it came from without a clear, or a turn of either that had begun. `already_known` lists exclusions that are not asked about. For learning that uses what a session was shown before, where `eval.is_excluded` asks about one turn only. Read by the lesson fit's evidence.
- **`eval.lesson_has_seen_excluded(lesson, already_known)`** (`20270101014200`, #717): the same for where a lesson came from, its session or its turn, by the time it was written.
- **`memory.lesson_fit_sees_excluded(fit)`** (`20270101014200`, #717): whether an exclusion that the fit did not know reaches a receipt it could have read, by the session that was given the lesson or by where the lesson came from. Asked when a fit is stored, whenever it is loaded and at every pass.
- **`memory.lesson_receipts_see_excluded(recorded_until, already_known)`** (`20270101014300`, #717): the same question for anything worked out from the lesson receipts recorded until then. A new, changed or withdrawn exclusion is announced on `mike.config_changed`, so every mike asks again at once.
- **`eval.wilson_low(p, n)`, `eval.wilson_high(p, n)`**: the Wilson 95% interval every family uses; NULL when n is 0.

## Evaluation runs and gates (`eval` schema, JC10)

Migrations `20260925000000_llm_calls_role_eval.sql` (the `llm.calls.role` CHECK gains `eval`) and `20260925000100_eval_runs.sql`.

- **`eval.runs`**: one row per `mike eval run`: a fixed label set (`split`, `tiers`, `holdout_batch`, `labels_as_of`, `label_count`, `label_ids_hash`, compared in code and never indexed) judged by one configuration (`bundle_id`, `rubric_version`, `input_builder_version`, `slices`, `model`). Mutable only in `status` (`running`, `paused_budget`, `complete`, `failed`, `cancelled`), `finished_at`, `cost_usd`, the item counters and `report`. `argv` holds the label options a resume reloads.
- **`eval.run_items`**: one row per subject turn: the gold `reaction_label_id`/`delivery_label_id`, the `memory.turn_verdicts` row (`mode = 'eval'`) holding the verdict and its whole input, `outcome` (`judged`, `refused`, `failed`, `skipped_unresolved`), `stratum`, `inclusion_prob` (nullable, never defaulted) and the correctness flags.
- **`eval.gates`**: one row per `mike eval gate` decision (candidate, baseline, optional noise run, `holdout_batch`, `verdict`, `floors`, `report`, `override_reason`), kept whatever the verdict so holdout reuse is countable. `eval.bundles.gate_run_id` now references it, and the bundle role CHECK gains `turn_judge_shadow`.

### `eval.alarms`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `kind` | text NOT NULL CHECK (kind IN ('label_mix_shift', 'unjudged_backlog', 'judge_stalled', 'budget_refusals', 'change_without_gate', 'gold_label_by_agent')) |
| `subject` | text NOT NULL |
| `first_seen_at` | timestamptz NOT NULL DEFAULT now() |
| `last_seen_at` | timestamptz NOT NULL DEFAULT now() |
| `cleared_at` | timestamptz |
| `evaluations` | integer NOT NULL DEFAULT 1 CHECK (evaluations >= 1) |
| `quiet_evaluations` | integer NOT NULL DEFAULT 0 CHECK (quiet_evaluations >= 0) |
| `detail` | jsonb NOT NULL |
| `acknowledged_at` | timestamptz |
| `ack_note` | text |

### `eval.axis_labels`

| Column | Definition |
|---|---|
| `axis` | text NOT NULL |
| `label` | text NOT NULL |
| `subject_kinds` | text[] NOT NULL |
| `sort_order` | integer NOT NULL |
| `description` | text NOT NULL |

### `eval.bundles`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `role` | text NOT NULL CHECK (role IN ('turn_judge', 'session_judge', 'steerer')) |
| `subject_key` | text NOT NULL DEFAULT '' |
| `origin` | text NOT NULL CHECK (origin IN ('resolver', 'candidate')) |
| `status` | text NOT NULL CHECK (status IN ('candidate', 'shadow', 'live', 'live_ungated', 'retired')) |
| `components` | jsonb NOT NULL |
| `content_sha256` | text NOT NULL |
| `build_sha` | text NOT NULL |
| `build_dirty` | boolean NOT NULL DEFAULT false |
| `cause` | jsonb NOT NULL DEFAULT '{}'::jsonb |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `superseded_at` | timestamptz |
| `superseded_by_id` | bigint REFERENCES eval.bundles(id) |
| `gate_run_id` | bigint |
| `promoted_at` | timestamptz |
| `override_reason` | text |

### `eval.class_map`

| Column | Definition |
|---|---|
| `production_axis` | text NOT NULL |
| `production_class` | text NOT NULL |
| `label_axis` | text NOT NULL |
| `label_value` | text NOT NULL |
| `replied_counts_as_negative` | boolean NOT NULL DEFAULT false |

### `eval.embedding_drift`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `day` | date NOT NULL |
| `stream` | text NOT NULL CHECK (stream IN ('prompt', 'ending', 'correction')) |
| `embedder_key` | text NOT NULL |
| `drift_version` | text NOT NULL |
| `n_current` | integer NOT NULL CHECK (n_current >= 0) |
| `n_baseline` | integer NOT NULL CHECK (n_baseline >= 0) |
| `distance` | double precision |
| `z` | double precision |
| `prior_days` | integer NOT NULL CHECK (prior_days >= 0) |
| `prior_mean` | double precision |
| `prior_sd` | double precision |
| `status` | text NOT NULL CHECK (status IN ('scored', 'warming', 'too_few_items')) |
| `computed_at` | timestamptz NOT NULL DEFAULT now() |

### `eval.gates`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `candidate_run_id` | bigint NOT NULL REFERENCES eval.runs(id) |
| `baseline_run_id` | bigint NOT NULL REFERENCES eval.runs(id) |
| `noise_run_id` | bigint REFERENCES eval.runs(id) |
| `holdout_batch` | text |
| `verdict` | text NOT NULL CHECK (verdict IN ('pass', 'fail', 'incomplete')) |
| `floors` | jsonb NOT NULL |
| `report` | jsonb NOT NULL |
| `override_reason` | text |

### `eval.import_batches`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `source_key` | text NOT NULL UNIQUE |
| `manifest` | jsonb NOT NULL |
| `counts` | jsonb NOT NULL |
| `imported_at` | timestamptz NOT NULL DEFAULT now() |
| `imported_by` | text NOT NULL |

### `eval.labels`

`trg_eval_labels_correction_qualifications_row_changed` (`20261120167500_correction_qualifications_row_changed.sql`) publishes `{table: "correction_qualifications", id: "eval.labels:<newest id>", session_id: null, op}` on `proxy.row_changed` once for each INSERT statement that wrote at least one `subject_kind = 'turn'`, `axis = 'reaction'`, `label = 'corrected'` row (a statement-level trigger over the new rows, so a bulk import notifies once). The semantic worker's correction tagger waits for it, or for the matching verdict notice on `memory.turn_verdicts`, before it asks again for corrections without a pattern assignment.

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `subject_kind` | text NOT NULL CHECK (subject_kind IN ('turn', 'session_end', 'evaluation', 'intervention')) |
| `subject_id` | bigint NOT NULL |
| `operator_turn_id` | bigint NOT NULL |
| `session_id` | bigint NOT NULL |
| `session_uuid` | uuid NOT NULL |
| `axis` | text NOT NULL |
| `label` | text NOT NULL |
| `action` | text NOT NULL DEFAULT 'assert' CHECK (action IN ('assert', 'withdraw')) |
| `tier` | text NOT NULL CHECK (tier IN ('gold', 'relayed', 'auto_shadow', 'seed')) |
| `method` | text NOT NULL CHECK (method IN ('operator_click', 'operator_confirmed_relay', 'relayed_quote', 'next_message_auto', 'double_blind_adjudicated', 'single_model')) |
| `split` | text NOT NULL |
| `tags` | text[] NOT NULL DEFAULT '{}' |
| `severity` | text CHECK (severity IN ('none', 'minor', 'major', 'severe')) |
| `confidence` | text |
| `evidence` | text |
| `note` | text |
| `source` | text NOT NULL |
| `provenance` | jsonb NOT NULL DEFAULT '{}'::jsonb |
| `inclusion_prob` | double precision CHECK (inclusion_prob > 0 AND inclusion_prob <= 1) |
| `verdict_snapshot` | jsonb |
| `verdict_bundle_id` | bigint |
| `import_batch_id` | bigint REFERENCES eval.import_batches(id) |
| `supersedes_id` | bigint REFERENCES eval.labels(id) |
| `created_at` | timestamptz NOT NULL DEFAULT now() |

An eval-run review (the `/sessions/labelling/accuracy/{run}/review` page, Sessions › Review labels) is stored as ordinary gold
labels, not a separate table. Recording a decision posts the axes the operator answered (the
disputed ones; an undisputed axis is not re-saved) through the SPA-only
`POST /api/eval/labels` with `context = 'eval_review'` and `eval_run_id`, which lands in
`provenance.eval_run_id`; the handler refuses an `eval_run_id` whose run has no item for the
turn. A decision that keeps the run's gold writes the same labels at tier `gold`, which is a
true statement (the operator confirmed them) and changes no future label set's values.
"Reviewed for run N" means a gold assert with `provenance ->> 'eval_run_id' = N` exists.
`eval.run_items`, the seed rows it points at and the run's report are never rewritten, and
`eval.labels_as_of(run.labels_as_of)` still reproduces the labels the run was scored on.

**What counts.** `eval.labels_as_of(at)` has every label that stood at that time, and is for showing them. `eval.counted_labels_as_of(at)` (`20270101013300`, #718) leaves out the unverified reviews (`eval.is_unverified_review`): a label clicked on the review page, and one a session passed on whose quoted words are in no turn the operator typed. Accuracy runs, `eval.rates`, promotion gates, and the corrections that mike groups and searches read the second. The labels of tier `seed` were given by models, so a score is agreement with those models and no proof. A turn whose shown answer is not the judge's (`operator_turns.outcome_source` is `review` or `operator`) is left out of the judge's accuracy. `EvalRunRow.unverified_reviews` counts the turns of a run that were scored with one; `mike eval gate` refuses such a run.

### `eval.population_exclusions`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `session_id` | bigint NOT NULL |
| `operator_turn_id` | bigint |
| `reason` | text NOT NULL CHECK (reason IN ('skill_eval_batch', 'scratch_project', 'probe_prompt')) |
| `import_batch_id` | bigint NOT NULL REFERENCES eval.import_batches(id) |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `withdrawn_at` | timestamptz |

### `eval.rates`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `rollup_id` | bigint NOT NULL REFERENCES eval.rollups(id) ON DELETE CASCADE |
| `family` | text NOT NULL CHECK (family IN ('accuracy', 'label_mix', 'base_rate', 'steer_calibration', 'pattern_tagging')) |
| `metric` | text NOT NULL CHECK (metric IN ('precision', 'recall', 'share', 'fire_rate', 'fire_precision', 'fire_recall')) |
| `population` | text NOT NULL CHECK (population IN ('real_turns', 'replied_real_turns', 'real_session_ends', 'steerer_evaluations', 'labelled_turns')) |
| `scope_kind` | text NOT NULL CHECK (scope_kind IN ('global', 'project')) |
| `project_id` | bigint |
| `window_start` | timestamptz |
| `window_end` | timestamptz NOT NULL |
| `window_days` | integer CHECK (window_days IS NULL OR window_days > 0) |
| `role` | text NOT NULL CHECK (role IN ('turn_judge', 'session_judge', 'steerer')) |
| `bundle_id` | bigint |
| `bundle_label` | text |
| `axis` | text NOT NULL |
| `class` | text NOT NULL |
| `label_tier` | text |
| `label_split` | text |
| `label_source` | text |
| `dimension` | text |
| `dimension_value` | text |
| `steerer_id` | bigint |
| `question` | text |
| `mode` | text |
| `k` | integer NOT NULL CHECK (k >= 0) |
| `n` | integer NOT NULL CHECK (n >= k) |
| `value` | double precision |
| `ci_low` | double precision |
| `ci_high` | double precision |
| `weighted` | boolean NOT NULL DEFAULT false |
| `n_effective` | double precision |
| `detail` | jsonb NOT NULL DEFAULT '{}'::jsonb |

### `eval.repeat_pair_answers`

Added by `20261231223000_eval_repeats_kept.sql`, without copies of the messages since `20270101014350`. Whether two of the operator's messages ask for the same thing, as the decision point `repeats_group` answered it, for "What you keep saying" on `/sessions/improvement`. Written and read by `store/persistence/improvement/repeats_kept.rs`. An answer counts for its two texts in whatever turns they stand; it is found by their digests, the question and the model that answered (`question` holds both), so a change of any of them is asked again. Two versions of mike with different question sets each keep their own answer.

| Column | Definition |
|---|---|
| `turn_a_id`, `turn_b_id` | bigint NOT NULL REFERENCES memory.operator_turns(id) ON DELETE CASCADE; CHECK (turn_a_id < turn_b_id); PRIMARY KEY (turn_a_id, turn_b_id, question_set) |
| `question_set` | text NOT NULL; the version of the question, as in `decisions.records.question_set` |
| `question` | jsonb NOT NULL; the question as it was put to the model |
| `digest_a`, `digest_b` | text; `decisions.learning_text_digest` (SHA-256) of the two messages as they were judged. NULL in older rows |
| `text_a`, `text_b` | text; the messages themselves, only in older rows. They are compared and never read out. CHECK: each message has a digest or a text, not both |
| `same` | double precision CHECK (same BETWEEN 0 AND 1); 0.8 or above counts as the same. NULL when the model was asked and gave no answer for the pair, which is then not asked again |
| `record_id` | bigint; `decisions.records.id` of the call that answered (no FK) |
| `answered_at` | timestamptz NOT NULL DEFAULT now() |

Index: `idx_repeat_pair_answers_turn_b` `(turn_b_id)`, for the cascade.

### `eval.repeat_results`

Added by `20261231223000_eval_repeats_kept.sql`. The last result of `GET /api/improvement/repeats` as the page asks for it, so one row, with the operator's messages whole. The page is answered from it; a renewal runs behind once it is 15 minutes old. A result is not served, and a renewal is due at once, when a session or turn was left out (`eval.population_exclusions`) after its messages were read. The queries that read the messages skip what is left out.

| Column | Definition |
|---|---|
| `weeks` | bigint PRIMARY KEY CHECK (weeks BETWEEN 1 AND 52); the number of weeks the page shows |
| `result` | jsonb; the response body. NULL until the first renewal has ended |
| `computed_at` | timestamptz; NULL exactly when `result` is |
| `read_at` | timestamptz; the messages in `result` were read after this. NULL when not known |
| `claimed_at` | timestamptz; when the newest renewal was claimed, and `read_at` once it stores its result |
| `claim` | bigint NOT NULL; counts the renewals. A renewal stores its result only while its own number is the newest |
| `claimed_until` | timestamptz; until when the newest renewal may run, NULL once it has stored its result |
| `machine_uuid` | uuid; the machine that claimed the newest renewal |

### `eval.rollups`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `for_day` | date NOT NULL |
| `sql_version` | text NOT NULL |
| `mode` | text NOT NULL CHECK (mode IN ('scheduled', 'backfill', 'manual')) |
| `labels_as_of` | timestamptz NOT NULL |
| `started_at` | timestamptz NOT NULL DEFAULT now() |
| `finished_at` | timestamptz |
| `rows_written` | integer |

### `eval.run_items`

| Column | Definition |
|---|---|
| `run_id` | bigint NOT NULL REFERENCES eval.runs(id) ON DELETE CASCADE |
| `operator_turn_id` | bigint NOT NULL REFERENCES memory.operator_turns(id) ON DELETE CASCADE |
| `reaction_label_id` | bigint REFERENCES eval.labels(id) |
| `delivery_label_id` | bigint REFERENCES eval.labels(id) |
| `turn_verdict_id` | bigint REFERENCES memory.turn_verdicts(id) ON DELETE SET NULL |
| `outcome` | text NOT NULL CHECK (outcome IN ('judged', 'refused', 'failed', 'skipped_unresolved')) |
| `stratum` | text NOT NULL DEFAULT 'all' |
| `inclusion_prob` | double precision CHECK (inclusion_prob IS NULL OR (inclusion_prob > 0 AND inclusion_prob <= 1)) |
| `reaction_correct` | boolean |
| `delivery_correct` | boolean |
| `created_at` | timestamptz NOT NULL DEFAULT now() |

### `eval.runs`

| Column | Definition |
|---|---|
| `id` | bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY |
| `created_at` | timestamptz NOT NULL DEFAULT now() |
| `finished_at` | timestamptz |
| `purpose` | text NOT NULL CHECK (purpose IN ('measure', 'noise', 'ablation')) |
| `status` | text NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'paused_budget', 'complete', 'failed', 'cancelled')) |
| `bundle_id` | bigint NOT NULL REFERENCES eval.bundles(id) |
| `rubric_version` | text NOT NULL |
| `input_builder_version` | text NOT NULL |
| `slices` | text[] NOT NULL DEFAULT '{}' |
| `model` | text NOT NULL |
| `split` | text NOT NULL CHECK (split IN ('dev', 'holdout')) |
| `tiers` | text[] NOT NULL |
| `holdout_batch` | text |
| `labels_as_of` | timestamptz NOT NULL |
| `label_count` | integer NOT NULL CHECK (label_count >= 0) |
| `label_ids_hash` | text NOT NULL |
| `repeat_of_run_id` | bigint REFERENCES eval.runs(id) |
| `max_usd` | double precision NOT NULL CHECK (max_usd >= 0) |
| `cost_usd` | double precision NOT NULL DEFAULT 0 |
| `items_judged` | integer NOT NULL DEFAULT 0 |
| `items_refused` | integer NOT NULL DEFAULT 0 |
| `items_failed` | integer NOT NULL DEFAULT 0 |
| `report` | jsonb |
| `argv` | jsonb NOT NULL |

### `eval.turn_splits`

| Column | Definition |
|---|---|
| `operator_turn_id` | bigint PRIMARY KEY |
| `split` | text NOT NULL CHECK (split IN ('dev', 'holdout')) |
| `split_reason` | text NOT NULL CHECK (split_reason IN ('seed_import', 'holdout_import', 'hash')) |
| `assigned_at` | timestamptz NOT NULL DEFAULT now() |

## Domain: `sync`

Added in migration `20260621000001_sync_bookkeeping.sql`. Source-side bookkeeping for the local-DB-fallback
resync worker (see [`LOCAL_DB_FALLBACK.md`](LOCAL_DB_FALLBACK.md)) — durable state the worker reads and writes
when pushing locally-captured rows up to the remote DB. Only populated on a local fallback DB; empty and
harmless on the remote DB or any instance that never acted as a fallback source (every migration runs on
every DB).

### `sync.cursor`

Per-source-table high-water mark of the largest local surrogate id already pushed to the remote DB. Fact
tables are append-only (`GENERATED ALWAYS AS IDENTITY` ids only grow), so `id > last_local_id` is exactly the
unsynced set — an incremental, resumable, idempotent cursor.

| Column | Type | Purpose |
|---|---|---|
| `table_name` | `TEXT PRIMARY KEY` | Schema-qualified source table, e.g. `requests.requests` |
| `last_local_id` | `BIGINT NOT NULL DEFAULT 0` | Largest local id of this table already pushed remotely; for `requests.sent_messages`, which has no id, the largest `request_id` |
| `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | Last cursor advance |

**Indexes:** none beyond the PK — one row per synced fact table, never joined on.

---

### `sync.id_map`

Durable local→remote surrogate id remapping. Local and remote DBs assign `GENERATED ALWAYS AS IDENTITY` ids
independently, so a local row's id is meaningless remotely; the worker records the mapping here after each
remote insert and resolves every child FK through it before inserting the child. Persisting it (rather than
holding it in memory per run) is what makes replay idempotent across restarts — a `(table_name, local_id)`
already present is already remote and is skipped, not re-inserted.

| Column | Type | Purpose |
|---|---|---|
| `table_name` | `TEXT NOT NULL` | Schema-qualified source table; part of the composite PK |
| `local_id` | `BIGINT NOT NULL` | Surrogate id in the LOCAL DB; part of the composite PK |
| `remote_id` | `BIGINT NOT NULL` | Surrogate id the same row received in the REMOTE DB |
| `synced_at` | `TIMESTAMPTZ NOT NULL DEFAULT NOW()` | When the mapping was recorded |

**Constraints:** `PRIMARY KEY (table_name, local_id)` — also serves as the worker's "already synced?" lookup index.

**Indexes:** none beyond the PK.

---

## Domain: `jobs`

### `jobs.runs`

Added in migration `20261031120000_scheduled_job_runs.sql`. One row per finished run of a
scheduled job (`crates/mike/src/scheduled_jobs/jobs.rs` `JOBS`), written by the job's worker when
the run ends (`PersistHandle::record_scheduled_job_run`). When the proxy starts, each worker reads
its latest row and its latest `schedule` row (`PersistHandle::latest_scheduled_job_runs`) to
restore the home page's Scheduled jobs panel, the period slot that already ran, and the failure
backoff. A run cut short by a proxy shutdown writes no row, so its slot runs again after the
restart. About fifteen rows a day per machine; no retention sweep.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | Surrogate key |
| `job_name` | `TEXT NOT NULL` | `Job.name`: `learning_promote`, `learning_audit`, `lessons_commit`, `usage_audit` |
| `machine_uuid` | `UUID NULL` | The machine that ran it (`machine.json`); `NULL` when that proxy had no identity. Per-machine jobs restore only their own machine's rows; leased jobs restore from any machine |
| `trigger` | `TEXT NOT NULL` | `schedule` or `manual` (`POST /api/scheduled-jobs/{name}/run`). Only `schedule` rows restore the period slot |
| `started_at` / `finished_at` | `TIMESTAMPTZ NOT NULL` | When the run started and ended; `finished_at >= started_at` |
| `duration_ms` | `BIGINT NOT NULL` | Wall time of the script |
| `result_kind` | `TEXT NOT NULL` | `succeeded`, `alarmed`, `exited`, `signalled`, `timed_out`, `unrunnable` (`runner::RunResult`) |
| `exit_code` | `INTEGER NULL` | Set exactly when `result_kind` is `succeeded`, `alarmed` or `exited` (CHECK) |
| `result_detail` | `TEXT NULL` | Why an `unrunnable` run could not start |
| `output_tail` | `TEXT NOT NULL` | The last 20 lines of stdout and stderr the runner keeps, newline-joined; for a learning promotion that raised an alarm, one line per file in conflict and the path of its report |
| `consecutive_failures` | `INTEGER NOT NULL` | Failures in a row after this run was recorded |
| `retry_after` | `TIMESTAMPTZ NULL` | The schedule's backoff hold after this run; `NULL` when none |

**Indexes:** `idx_jobs_runs_job_started`: `(job_name, started_at DESC)` — the latest-run reads.

---

## Domain: `wright`

### `wright.checks`

Added in migration `20261112090000_wright_checks.sql` (temet-ai/mike#72). One row per Wright check;
the watch worker loads the enabled rows due for each pass (`PersistHandle::enabled_wright_checks`).
Seeded with eleven checks; later migrations add and change rows. `GET/POST /api/wright/checks`, `PATCH/DELETE /api/wright/checks/{name}`
and the `wright_checks` MCP tool read and write it while mike runs.

Changes to the seeded set since then:

- `20261231230300_one_sided_labels.sql` (#1027) takes `text_origin`, which is asked no more, out of `calls_without_session`.
- `20261231218000_supply_verdicts_on_quiet_sessions.sql` (#793) takes `supply_verdict` out of `judged_after_end`: the pass judges a supplied item however long its session has been quiet or ended.
- `20261231212602_remove_verifier_and_turn_guard.sql` deletes `steerers_evaluating` with its problems' investigations, its follow-ups, inbox entries and remedies; takes the actors that no longer exist out of `calls_without_session`; and makes `steering_work_without_reader` report only LLM calls of a steerer that was disabled or deleted at the time.
- `20261231211000_wright_causes_continue.sql` (#781) adds `setting_no_machine_can_run`, taken out of `setting_machine_cannot_run`; gives `request_failures`, `lease_without_live_holder`, both setting checks and `llm_role_errors` a `wakes` list, and the lease check and `setting_machine_cannot_run` a `subject`; and moves `lease_without_live_holder` to the cadence `event`.
- `20261231210504_wright_scoped_work_check.sql` (#782) adds `scoped_work_stuck`: each actor in `state.actor_work` with a problem.
- `20261217100003_wright_state_checks.sql` (#633) adds four checks that read the states, each through `bounded::findings`: `lease_without_live_holder` (`state.worker_roles` status `holder_down`, `stopped` or `held_by_nobody`), `setting_machine_cannot_run` (the `setting:<key>` rows of `state.machine_now.capabilities`: an up holder that cannot run its setting, or a setting no up machine can run), `judged_after_end` (judge calls more than an hour after `sessions.session_lifecycle.ended_at`; param `window_hours` 24) and `calls_without_session` (`llm.calls` rows with no session whose actor is in `params.actors`, the `SESSION_ACTORS` list; `window_hours` 24). A block sent twice is the existing `injection_repeats`.
- `20261120166500_wright_waste_checks.sql` adds `idle_polls` (a statement run often by a role in `params.roles` that changes or returns almost no rows per call), `steering_work_without_reader` (steerer LLM calls made after their steerer was disabled or deleted) and `stale_launches` (open launches the launch reaper should have closed). It deletes the check `orphan_launches` and its remedy `close_orphan_launches` with every row that referred to them (investigations, follow-ups, inbox entries, the remedy's actions and changes, the check's runs, problems, episodes and causes), and narrows the `wright.remedies` CHECK constraints to the kinds `setting` and `notice` and the actions `notify_undelivered_sender`, `set_setting` and `disable_filter_rule`.
- `20261120166950_wright_checks_heal_unchanged_evidence.sql`: `slow_queries` (new param `stale_grace_minutes`) and `idle_polls` leave a statement unflagged, so its problem heals, when nothing has called it since its evidence, and do not reopen a closed problem from evidence that has not changed.
- `20261120166960_wright_checks_report_current_problems.sql`: `steering_work_without_reader` and `wright_engineer_runs` report only while the last wasted call or failed run is within `params.recent_minutes`, not for the whole lookback.
- `20261120166965_idle_polls_one_hour_window.sql` shortens `idle_polls`' window so a statement fixed early in it does not stay flagged on its old rate.
- `20261120166800_wright_repair_22_superseded.sql` drops repair 22 and closes the two problems it served, because its target statement was replaced.
- `20261120166990_idle_polls_statement_counters.sql` adds `wright.statement_counters` (`queryid`, `taken_at`, `calls`, `rows`, `total_ms`, `stats_since`; primary key `queryid, taken_at`). The watch runner fills it before each `idle_polls` pass (`watch/counters.rs`): a new snapshot of every statement of a role in `params.roles` once its newest is `min_window_minutes` old or its counters were reset, keeping the two newest per statement and dropping statements not seen for 6 hours. `idle_polls` now judges each statement from its newest snapshot at least `min_window_minutes` old instead of from episode bases, so a statement it never flagged is no longer judged over its whole history; the param `window_hours` goes.
- `20261129060000_wright_corrections_without_result_daily.sql` adds `corrections_without_result` (source `workers`, daily, params `window_days` 14, `settle_days` 2, `min_lessons` 10), which until then lived only in the capture DB at cadence `regular`: it reports lessons made from corrections settled `settle_days` to `window_days` ago that never reached a session and were not rejected by the operator, grouped by why, and eligible corrections the lesson proposer never looked at. Its `reached` CTE is `MATERIALIZED`, so the delivery probes run once and not once per lesson (425,000 shared blocks a run before, 20,000 after). `20261129100000_wright_corrections_without_result_bounded.sql` ends its query in `LIMIT 200`, like every seeded query. `20261231211600_wright_corrections_need_a_project.sql` leaves out corrections of sessions on the `(no project)` sentinel, which the proposer waits with (mike#570).
- `20261124170000_wright_repeated_messages.sql` adds the check `repeated_messages`: over `window_hours` (6) of messages stored (`messages.messages.last_seen`, which is never updated after insert), it counts the copies of a message its session already stored in that window, grouped by the `predecessor_rule` of the request that first used each copy, and reports a rule with `min_repeats` (50) repeats or more that are `max_repeat_share` (0.1) or more of what it stored; the evidence names the rule, the counts, the repeated bytes, the sessions and the newest request that stored a repeat.
- `20261127120000_wright_reads_outpace_writes_named_relations.sql` adds `wright.statement_relations(statement_text text) RETURNS TABLE (relid oid)` (SQL, `STABLE`): the relations named after FROM and JOIN in a statement, read with one regex and looked up in `pg_class` by name (an unqualified name is in schema `public`; only `r`, `p`, `v`, `m` relations outside `pg_*` and `information_schema`). `reads_outpace_writes` reads it once per busy statement instead of joining every busy statement with every relation through a per-relation regex (`b.query ~* r.pattern`), which ran busy × relations regexes on every pass.
- `20261124150000_wright_query_checks_full_text.sql` captures the whole statement of the query checks (`slow_queries`, `reads_outpace_writes`, `idle_polls`) without touching a problem's identity. A problem is identified by `UNIQUE (check_name, scope, resource)`, and a btree entry cannot hold a whole statement (a first version of this migration that put it in the resource failed on a row of 22000 bytes), so the resource stays `query <queryid>: ` plus the first 120 characters of the collapsed text. The evidence field `query` of the three checks is the whole text (it was cut at 160, and at 4000 for `slow_queries`), and `slow_queries` compares whole collapsed texts to find a statement that came back under a new queryid (`text_key`, it compared the first 120 characters). `wright.problems.statement` (`TEXT NULL`, not indexed, null for a check that is not about a statement) holds the whole text: `open_findings.sql` sets it from the evidence `query` of a `scope = 'query'` finding on every pass and rewrites it only when it changed; the migration fills it for existing query problems, open or healthy, from `pg_stat_statements` by the queryid in the resource, where the statement is still there and starts with the text the resource names. The view `wright.cause_queue` gains `statement`, the representative problem's, after its existing columns.
- `20261123100000_wright_reads_outpace_writes.sql` adds `wright.table_counters` (`taken_at`, `relid`, `writes`: `n_tup_ins + n_tup_upd + n_tup_del` from `pg_stat_user_tables`; primary key `taken_at, relid`) and the check `reads_outpace_writes`. The runner writes every table's counters in the same transaction as each statement snapshot and deletes a table snapshot once no statement snapshot has its `taken_at`. The check reports a read-only statement run `calls_per_hour` or more times an hour that is read `reads_per_write` or more times per row written to the tables its FROM and JOIN clauses name (through views and partitions), over the `idle_polls` window, whether or not it returns rows.

| Column | Type | Purpose |
|---|---|---|
| `name` | `TEXT PRIMARY KEY` | `^[a-z][a-z0-9_]{2,62}$` (CHECK) |
| `source` | `TEXT NOT NULL` | `logs`, `capture_db`, `mcp_tools`, `page`, `hooks`, `workers` or `sessions` (CHECK) |
| `cadence` | `TEXT NOT NULL` | `event` (when a change in `params.wakes` happens; on the five-minute pass only with an open problem, after a failed run, with no whole run in the last hour, or without the change feed), `regular` (every 5 minutes) or `daily` (once a UTC day) |
| `expects` | `TEXT NOT NULL` | What a healthy run looks like; non-blank (CHECK) |
| `probe` | `TEXT NOT NULL` | `sql`, `logs` or `cold_forks` (a Rust probe) |
| `query` | `TEXT NULL` | The read a `sql` probe runs; non-blank exactly when `probe = 'sql'` (CHECK). Returns `(scope text, resource text, evidence jsonb)` rows and reads its thresholds from `$1` |
| `params` | `JSONB NOT NULL DEFAULT '{}'` | A JSON object bound as `$1` to a sql query; for `logs`, `{level, repeats, window_minutes}`; for `cold_forks`, `{window_hours, cache_ttl_minutes}`. `wakes` lists the changes that run the check (`request_error`, `machine`, `link`, `dependency`, `role`, `settings`); `subject` (`role` or `machine`) says its query can be narrowed through `$1->'subjects'`, which the runner binds |
| `enabled` | `BOOLEAN NOT NULL DEFAULT true` | A disabled check is not run; its runs and problems stay |
| `created_at` / `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | `updated_at` is set by every `PATCH` |

`wright.check_runs.check_name` and `wright.problems.check_name` reference `wright.checks(name)` with
`ON DELETE CASCADE`: removing a check removes its runs, problems and episodes.

`wright.check_runs.boot_id` (`BIGINT`, no foreign key; `20261211100010_wright_check_runs_boot_id.sql`, #629) is the mike boot that ran the check, written by `insert_run.sql` from `mike_state::current_boot()`, so a run can be traced to the build behind it.

`subject`, `woken_by` (`TEXT[]`) and `woken_at` (#781): the one role or machine a narrowed run looked at (null for a whole run), the changes that caused the run and when the first was seen. `wright.problems.subject` is the role or machine a narrowed check found the problem for, from the evidence. A run for one subject closes only problems of that subject, and `latest_runs.sql`, `action_measure.sql` and `repairs_mark_healthy.sql` do not take it for a run of another.

### `wright.investigations` and `wright.findings`: continuing a cause

Columns added by `20261231211000_wright_causes_continue.sql` (temet-ai/mike#781). `wright.investigations`: the mode `compare`; `boot_id`; `input_bytes` (brief and input files); `refused_output` (what a live run wrote that was not accepted, at most 16 KB); `cost_usd` (Claude Code's list-price estimate for this run alone, null when it gave none); `resumed_from` (the finding whose conversation the run continued) and `compares` (the finding a comparing run compares), both `REFERENCES wright.findings(id) ON DELETE SET NULL`. `wright.findings`: `continues` (the newest accepted finding of the cause before it), `cause_id` (the cause when it was accepted; the cause it belongs to now is that of its problem), `ruled_out` (`JSONB`, an array of texts) and `compared_at` (null until compared with the other causes).

### `wright.open_questions`

What an accepted finding left open (`20261231211000`, #781). Columns: `id`, `problem_id` and `finding_id` (`ON DELETE CASCADE`), `question` (1 to 400 characters, CHECK), `answer` (null while open), `answered_by` (`REFERENCES wright.findings(id) ON DELETE SET NULL`), `created_at`. A question stays open until a finding of the same cause answers it by id. It belongs to a cause through its problem, so a merge or a separation moves it.

### `wright.provider_threads`

The Claude conversation of an accepted finding, kept as a file on one machine (`20261231211000`, #781). `finding_id` is the primary key (`ON DELETE CASCADE`). Columns: `purpose` (`investigate` or `root_cause`), `machine_uuid`, `session_uuid`, `program` (the Claude Code executable), `model`, `context_tokens`, `total_usd`, `sha256` of the file, `last_request_at`, and `dropped_at` with `drop_reason` once the file is gone (`expired`, `not_found`, `too_long`). The rows stay for the figures.

### `wright.reply_jobs` and `wright.actions`: fences

`fence` (`BIGINT NOT NULL`, `20261231211000`, #781) goes up each time a reply job is claimed or an unfinished known fix is taken over. Every later write names it, so the runner that lost the work changes nothing. `reply_jobs.claim_machine_uuid` and `claim_boot_id` name the claimer.

### `wright.followups`

Added in migration `20261115050000_wright_followups.sql` (temet-ai/mike#269). One row per piece of
follow-up work an engineer run found that is not a fix for its own problem. The follow-up worker
(lease `wright_followups`) files each `open` row as a `wright` GitHub issue and hands it to a fixer
session. Read at `GET /api/wright/followups`; Wright's conversation lists a problem's follow-ups
through `PersistHandle::web().wright_followups_for_problem`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `kind` | `TEXT NOT NULL` | `check_tuning`, `code_defect`, `hardening` or `root_cause` (CHECK) |
| `check_name` | `TEXT NULL` | References `wright.checks(name)` `ON DELETE SET NULL` |
| `owning_part` | `TEXT NULL` | Repository path the work belongs to |
| `title` / `body` | `TEXT NOT NULL` | Non-blank; title at most 200 characters (CHECK) |
| `state` | `TEXT NOT NULL DEFAULT 'open'` | `open` (not filed), `filed` (issue exists), `handed_off` (a fixer works it), `fixed`, `dropped`, `stuck` (fixers ended `max_attempts` times without finishing) (CHECK) |
| `issue_number` / `issue_url` | `INTEGER NULL` / `TEXT NULL` | Required once the state is `filed`, `handed_off` or `fixed` (CHECK) |
| `attempts` | `INTEGER NOT NULL DEFAULT 0` | Fixer sessions that ended without finishing |
| `fixer_session` | `UUID NULL` | Required while `handed_off` (CHECK `followups_handed_off_has_fixer`) |
| `fixer_machine_uuid` | `UUID NULL` | FK → `projects.machines(machine_uuid)`. The fixer's machine, required while `handed_off` (CHECK `followups_handed_off_has_fixer`, moved here by `20261222100001_followups_drop_fixer_machine.sql`, #671); the follow-up SQL and the `wright_followups` check read its name from `projects.machines` by this uuid (`sql/followups/to_file.sql`, `tracked.sql`, `next_handoff.sql`). Added by `20261209100005_followups_fixer_machine_uuid.sql` (#628); the text column `fixer_machine` it replaced is dropped |
| `filed_at` / `handed_off_at` / `closed_at` / `closed_reason` | `TIMESTAMPTZ NULL` / `TEXT NULL` | `closed_at` is set exactly when the state is `fixed` or `dropped` (CHECK) |
| `created_at` / `updated_at` | `TIMESTAMPTZ NOT NULL DEFAULT now()` | |

**Indexes:** `uq_wright_followups_one_live` is unique on `(kind, COALESCE(check_name, ''),
COALESCE(owning_part, ''))` where the state is `open`, `filed`, `handed_off` or `stuck`: a second
finding on the same thing becomes evidence on the open row. `idx_wright_followups_state (state, id)`
serves the list; `idx_wright_followups_check` serves the per-check read.

`wright.investigations.followup_id` (`BIGINT NULL REFERENCES wright.followups(id) ON DELETE SET
NULL`) names the follow-up an engineer run was started for.

Migration `20261118100000_wright_fix_batches.sql` adds the state `batched` (the fixer committed on the
day's branch; `batch_id` and `batch_commit_sha` are then required by CHECK `followups_batched_has_commit`)
and widens `uq_wright_followups_one_live` and `followups_issued_has_number` to include it, and adds
`wright.followup_limits.fix_host` (`TEXT NOT NULL DEFAULT 'omit'`, non-blank), the machine that commits
every Wright fix.

### `wright.fix_batches`

One row per UTC day of Wright fixes (migration `20261118100000_wright_fix_batches.sql`). Repair runs and
issue fixers commit to `branch` (`wright/fixes`; a held batch's branches are renamed `wright/held-<id>[-n]`; rows from before 2026-12-01 carry `wright/fixes-YYYY-MM-DD`) in `worktree` on the fix host
(`machine_uuid`); after the day ends the branch is rebased and opened as one
pull request, which is squash-merged once its checks have passed. Read at `GET /api/wright/fix-batches`.

| Column | Type | Purpose |
|---|---|---|
| `id` | `BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY` | |
| `day` | `DATE NOT NULL UNIQUE` | The UTC day the batch collects |
| `branch` / `branches` / `worktree` | `TEXT NOT NULL` / `TEXT[] NOT NULL` / `TEXT NOT NULL` | `branch` is the branch the current gate pushes; `branches` lists every one used (a name taken on `origin` gets `-<n>`, so no push is forced) |
| `machine_uuid` / `base_sha` | `UUID NULL` / `TEXT NULL` | The fix host and the main commit the current gate is based on |
| `state` | `TEXT NOT NULL DEFAULT 'open'` | `open`, `closed`, `gating`, `refused` (held for the operator), `landed`, `failed` (CHECK) |
| `rounds` | `INTEGER NOT NULL DEFAULT 0` | Engineer rounds spent on a refused gate |
| `gate_exit` / `gate_output` / `gate_output_bytes` | `INTEGER NULL` / `TEXT NULL` / `INTEGER NULL` | The last gate; an output over 512 KB is not kept |
| `pushed_sha` | `TEXT NULL` | The commit pushed for the pull request, the only one Wright merges (migration `20261231235000_wright_fix_batches_pushed_sha.sql`) |
| `pull_ended_at` | `TIMESTAMPTZ NULL` | When the pull request of a batch that was not merged ended; it is not followed after that (migration `20261231235100_wright_fix_batches_pull_ended.sql`) |
| `pr_url` / `merge_sha` / `reason` | `TEXT NULL` | `reason` is required for `refused` and `failed`, `merge_sha` and `landed_at` for `landed` (CHECKs) |
| `created_at` / `closed_at` / `landed_at` / `updated_at` | `TIMESTAMPTZ` | `closed_at` is set in every state but `open` (CHECK) |

`wright.repairs.batch_id` (`BIGINT NULL REFERENCES wright.fix_batches(id)`) names a repair's batch.
The repair states `batched` and `dropped` were added; `wright_repairs_one_live_per_problem` is now
unique per problem over `editing`, `prepared`, `batched`, `landed` and `deployed`, and
`repairs_ended_has_reason` also requires a reason for `dropped`. `wright.cause_queue` counts a
`batched` follow-up as known.

The view `wright.repairable_findings` (`20261125200000_wright_own_path.sql`, made set-based without
correlated subqueries in `20261126095000_wright_repairable_findings_set_based.sql`) lists the findings a
repair run may take: established code defects with an owning part, whose problem is open or whose
finding is under 14 days old and not answered elsewhere, with no attempt yet or with fewer than
three attempts that all ended `interrupted` (a stop of mike, or a conflict with main).
`repair_live` marks a problem that already has a live repair. The repair state `ineffective` ends a
deployed repair whose problem opened again over 6 hours after the deploy or stayed open 8 days;
`healthy` needs 24 quiet hours and a later run of the problem's check.

The view `wright.followups_for_fixer` (`20261126100000_wright_followups_for_fixer.sql`) lists the
ids of `filed` follow-ups a fixer may take: it leaves out a `code_defect` the repair path owns (a
repair of its finding on the same part not ended `gate_failed`, `refused`, `dropped` or
`ineffective`, or a finding in `wright.repairable_findings`) and a `root_cause` answered by another
follow-up of its finding, each as a `NOT EXISTS` the planner turns into an anti-join. The hand-off picks from it, and the check `wright_followups` counts
"issues waiting for a fixer" from it.

### `wright.followup_findings`

The engineer findings that evidence a follow-up: `(followup_id, finding_id)` primary key, both
columns `ON DELETE CASCADE`, `created_at`, and `title` and `body` (#781), the words of the linked finding; the follow-up's own are those of the finding that opened it, which can belong to another cause. A `root_cause` follow-up opened from a recurring remedy
has none until its engineer run finishes. `idx_wright_followup_findings_finding (finding_id)`
serves the per-problem read.

### `wright.inbox`

Events for Wright's engineer (temet-ai/mike#321), written as they happen by statement-level
`AFTER UPDATE` triggers on `wright.repairs` (`gate_failed`, `refused`, `dropped`,
`landed`, `deployed`, `healthy`, `ineffective`), `wright.actions` (`verified`, `failed`, `refused`, `ineffective`, `undone`,
`undo_conflict`) and `wright.followups` (`filed`, `handed_off`, `fixed`, `dropped`, `stuck`), so
every writer posts without a call site. Columns: `check_name`, `problem_id` (null for a
follow-up), `kind` (`remedy`, `repair`, `followup`), `ref_id`, `state`, `summary`, `created_at`,
`read_by` and `read_at` (set until #781; nothing writes them now). An engineer run reads the events of
its cause's problems, and of the follow-ups linked to its findings, since the run of the cause's last
accepted finding (`sql/triage/thread.sql`), so one cause cannot use up another's news.
`idx_wright_inbox_problem` and `idx_wright_inbox_followup` serve the read.

### `wright.causes`

Wright's triage groups (migration `20261117210000_wright_triage.sql`). Columns: `id`, `check_name`
(`REFERENCES wright.checks(name) ON DELETE CASCADE`), `key` (`resource:<resource with numbers and
hashes as N, 60 characters>` or `run:<check run id>` for a check whose `params.group_by` is `run`),
`opened_at`, `merged_into` (`REFERENCES wright.causes(id) ON DELETE SET NULL`, set when the run that
compares an accepted finding, or the operator, folds this cause into another), `notified_at` (last mail to the operator
that the cause waited), `commented_at` (last recurrence comment on its follow-up's issue).
`UNIQUE (check_name, key)`. `wright.problems.cause_id` (`BIGINT NULL REFERENCES wright.causes(id)
ON DELETE SET NULL`, partial index `idx_wright_problems_cause`) is set once per problem by triage.
The view `wright.cause_queue` has one row per cause with an open problem: its representative
problem and episode (most observed), problem and observation counts, attempts, finding, live
follow-up and issue, whether a remedy answers the check, and `priority = problems + ln(1 +
observations) + days open + impact + ln(1 + amount)` (migration `20261125200000_wright_own_path.sql`:
`impact` is `wright.checks.impact`, 0 to 100, 8 for checks of undone or lost work and 4 for
`log_errors`; `amount` sums the `left_undone`, `lessons` and `failed` counts in the open episodes'
evidence). An episode's `observations` counts the passes that reported new evidence for it
(`open_findings.sql`): a check that reads a window of past events reports the same row on every pass,
and that row counts once until its evidence changes (temet-ai/mike#520). A finding whose repair ended `ineffective` no longer answers its cause. Migration `20261124140000_wright_cause_operator.sql` adds the
operator's controls to `wright.causes`: `pinned_at` (`TIMESTAMPTZ NULL`; a pinned cause comes before
every unpinned one), `operator_priority` (`DOUBLE PRECISION NULL`, between -1e12 and 1e12; when set
it replaces `priority` for that cause) and `group_id` (`BIGINT NULL REFERENCES
wright.cause_groups(id) ON DELETE SET NULL`, partial index `idx_wright_causes_group`; a group only
changes how the page shows a cause and has no effect on ranking). The view gains, after its
existing columns, `pinned`, `operator_priority`, `rank_priority` (`COALESCE(operator_priority,
priority)`) and `group_id`; every reader orders by `pinned DESC, rank_priority DESC, cause_id`.
`retry_at` (`20261231211000`, #781) is 30 minutes after the last failed investigation, doubling with each;
the engineer takes other causes until then.

### `wright.cause_groups`

The operator's named groups of causes (migration `20261124140000_wright_cause_operator.sql`):
`id` (identity), `name` (`TEXT NOT NULL UNIQUE`, non-blank), `created_at`. Deleting a group sets
`wright.causes.group_id` to null on its causes.

### `wright.cause_merges`

One row per cause absorbed by a merge (migration `20261124140000_wright_cause_operator.sql`): `id`
(identity), `root_cause_id` and `absorbed_cause_id` (both `REFERENCES wright.causes(id) ON DELETE
CASCADE`, different, indexed), `problem_ids` (`BIGINT[] NOT NULL`, the problems moved from the
absorbed cause), `by` (`operator` or `engineer`), `created_at` and `separated_at`. An engineer
merge (`same_cause_as` of the run that compares a finding) and an operator merge (cause to cause, from the Wright page)
both write rows. Separating is allowed only on an operator merge with `separated_at` null: it
clears the absorbed cause's `merged_into`, moves the listed problems that still sit in the root
cause back, and sets `separated_at`. Problems opened after the merge stay in the root, because
triage assigned them there. The partial index `idx_wright_cause_merges_root` serves the list of
live merges per root.

### `wright.followup_limits`

One row (`id boolean PRIMARY KEY CHECK (id)`), changed only through `PATCH
/api/wright/followup-limits` with the operator token.

| Column | Default | Range / meaning |
|---|---|---|
| `repo` | `temet-ai/mike` | Repository the issues go to; non-blank |
| `daily_filed` | 3 | Issues filed a day, 0 to 20 |
| `daily_handoffs` | 2 | Fixer sessions started a day, 0 to 10 |
| `max_attempts` | 2 | Fixer attempts before `stuck`, 1 to 5 |
| `recurrence_actions` | 10 | Verified actions of one remedy that make it recurring, 2 to 1000 |
| `recurrence_days` | 7 | Window for that count, 1 to 30 |
| `fixers` | `[]` | JSON array of `{machine, host, folder}`; empty means the local checkout |
| `updated_at` | `now()` | |

---

## Read-API Views (`mike` schema)

The views below project domain tables for the Rust REST/MCP layer. Use the current `mike`
schema name when querying them; `claude_proxy` was renamed in July 2026.

**Project columns.** `20261209110012_views_project_ids.sql` makes every view that exposes `project_path`
also expose the project's `project_uuid`, and `project_id` where the view lacked it, appended after the existing
columns, so readers key by id and treat `project_path` as a display value: `memory.operator_turns_v`, `memory.skill_evidence_v`,
`mike.session_steering_v`, `mike.session_summary_v`, `requests.requests_v` and
`tools.uses_v`.

### `mike.file_touches_v`

Thin pass-through over the capture-time `file_path` and `operation` columns on `tools.uses`. No CASE, no
UNION ALL, no tool-name list — path resolution happened at capture time in the Rust registry.

```sql
SELECT wire_tool_use_id, request_id, file_path, operation
FROM tools.uses
WHERE file_path IS NOT NULL
```

### `mike.operator_turn_aggregates_v`

Per-turn counts, sums, and arrays. Closed turns read the materialized cache columns on
`memory.operator_turns`. The single open turn computes live via two `GROUP BY` subqueries (joined through
`r.operator_turn_id = ot.id`). Token sums are in a separate subquery to avoid the
uses×diagnostics cross-product inflating them.

Columns: `turn_id`, `tool_call_count`, `tool_error_count`, `weasel_findings_count`, `total_input_tokens`,
`total_output_tokens`, `tools_used`, `agents_dispatched`, `files_touched`.

### `mike.operator_turn_text_v`

User prompt and concatenated assistant text per turn. Closed turns read
`memory.operator_turns.final_assistant_text`. The open turn `string_agg`s live from
`responses.stream_chunks` joined via `r.operator_turn_id = ot.id`. Columns: `turn_id`, `user_prompt`,
`final_assistant_text`.

### `mike.session_quality_v`

Added in migration `20260625000002_session_judge.sql` (GitHub issue temet-ai/mike-private#24). One row per session that has at
least one `session_judges.verdicts` row, carrying its **latest** verdict via `DISTINCT ON (v.session_id)
ORDER BY v.session_id, v.judged_at DESC, v.id DESC` — set-based, no correlated scalar subquery. Sessions
with no verdict row are excluded (`session_summary_v` LEFT JOINs this view to fill that gap with NULLs).

Columns: `session_id` (= `session_uuid::text`), `outcome`, `quality_score`, `rationale`, `judge_model`,
`rubric_version`, `judged_at`, `bundle_id`, then `verdict_id`, `end_turn_id`, `end_label`, `end_source`,
`end_rule`, `end_confidence`, `end_evidence`, `failure`, `failure_tags`, `severity`. It reads `mode = 'live'`
rows only.

### `eval.session_end_run_items`

Added in migration `20260925000500_session_end_classification.sql`. One row per ending turn of a
`mike eval run --role session_judge`: the gold `label` it was scored against, the `session_judges.verdicts`
row (`mode = 'eval'`) holding the whole input and output, the model's own `llm_end_label`, the
deterministic rule whose conditions held (`rule_fired`, recorded whether or not the run applied it), the
`effective_end_label` and the two correctness flags. `mike eval gate --role session_judge` scores four
variants (model only, +fleet-seat-v1, +done-v1, both) from it; `program-v1` applies in every variant but model
only, and one that gave `fleet_seat` counts as a `fleet-seat-v1` fire (`eval/session_end/score.rs`). Read at
`GET /api/eval/runs/{id}/session-end-items` (MCP `list_eval_session_end_items`).

Columns added by the judgement-context migrations (definition as migrated):

| Column | Definition |
|---|---|
| `run_id` | bigint NOT NULL REFERENCES eval.runs(id) ON DELETE CASCADE |
| `end_turn_id` | bigint NOT NULL REFERENCES memory.operator_turns(id) ON DELETE CASCADE |
| `session_id` | bigint NOT NULL REFERENCES sessions.sessions(id) ON DELETE CASCADE |
| `label_id` | bigint NOT NULL REFERENCES eval.labels(id) |
| `verdict_id` | bigint NULL REFERENCES session_judges.verdicts(id) ON DELETE SET NULL |
| `outcome` | text NOT NULL CHECK (outcome IN ('judged', 'refused', 'failed', 'skipped_unresolved')) |
| `label` | text NOT NULL CHECK (label IN ('done', 'closed_in_frustration', 'cut_off_neutral', 'fleet_seat', 'program_run', 'unclear')) |
| `llm_end_label` | text NULL CHECK (llm_end_label IS NULL OR llm_end_label IN ('done', 'closed_in_frustration', 'cut_off_neutral', 'fleet_seat', 'unclear')) |
| `rule_fired` | text NULL CHECK (rule_fired IS NULL OR rule_fired IN ('fleet-seat-v1', 'done-v1', 'program-v1')) |
| `effective_end_label` | text NULL |
| `llm_frustration_correct` | boolean NULL |
| `effective_correct` | boolean NULL |
| `created_at` | timestamptz NOT NULL DEFAULT now() |

### `mike.session_summary_v`

One row per session with project-joined metadata. Single-pass `GROUP BY (s.id, p.id, mdl.last_models,
sq.outcome, sq.quality_score, sq.judged_at)` — no correlated subqueries. `request_count` and `last_models`
are computed here (not stored on `sessions.sessions`). `last_path` was dropped (always `/v1/messages`, no
information content). `session_outcome`/`session_quality_score`/`session_judged_at` are sourced via LEFT
JOIN to `session_quality_v` and NULL when the session has not yet been judged. `overview`/
`overview_generated_at` pass through unchanged from `sessions.sessions` (see the `sessions` domain above for
the tri-state invariant).

Columns: `session_id` (= `session_uuid::text`), `project_path`, `first_seen`, `last_seen`, `last_status`,
`title`, `pinned`, `project_pinned`, `request_count`, `last_models`, `session_outcome`,
`session_quality_score`, `session_judged_at`, `overview`, `overview_generated_at`, `project_id`, `cwd`,
`project_resolution`, `project_uuid`. `project_id` and `project_uuid` are NULL for an unresolved session and for
the `(no project)` sentinel.

---

## Triggers

### NOTIFY triggers (power the WS live feed — channel `proxy.row_changed`)

| Trigger | Table | Timing | Channel |
|---|---|---|---|
| `trg_requests_row_changed` | `requests.requests` | AFTER INSERT OR UPDATE OR DELETE | `proxy.row_changed` |
| `trg_sessions_row_changed` | `sessions.sessions` | AFTER UPDATE | `proxy.row_changed` |
| `trg_filter_rules_row_changed` | `rules.rules` | AFTER INSERT OR UPDATE OR DELETE | `proxy.row_changed` |
| `trg_prompt_compositions_row_changed` | `overrides.overrides` | AFTER INSERT OR UPDATE OR DELETE | `proxy.row_changed` |
| `trg_mailbox_messages_row_changed_update` | `mailbox.messages` | AFTER UPDATE, when a listed column changed, a hold is lifted (`held_until_turn` true to false) or a claim is released (`claimed_at` set to NULL); `20261120166100`. Each change sends one notice naming the recipient and, when the sender is another session, one naming the sender (`20261120167800`) | `proxy.row_changed` |
| `trg_lessons_row_changed` | `memory.lessons` | AFTER INSERT OR DELETE; `20261120166400` | `proxy.row_changed`, table `lessons` |
| `trg_lessons_row_changed_update` | `memory.lessons` | AFTER UPDATE, only when `stage_id`, `embedded_at`, `project_id`, `source_id` or `revision` changed | `proxy.row_changed`, table `lessons` |
| `trg_lesson_shape_findings_row_changed`, `trg_lesson_shape_findings_row_changed_update` | `memory.lesson_shape_findings` | AFTER INSERT OR DELETE; AFTER UPDATE only when `resolution` or `lesson_id` changed | `proxy.row_changed`, table `lessons` |
| `trg_rejudge_runs_row_changed`, `trg_rejudge_runs_row_changed_update` | `eval.rejudge_runs` | AFTER INSERT OR DELETE; AFTER UPDATE when the row changed | `proxy.row_changed`, table `rejudge_runs` |
| `trg_guard_thresholds_row_changed`, `trg_guard_thresholds_row_changed_update` | `steering.guard_thresholds` | AFTER INSERT OR DELETE; AFTER UPDATE when the row changed | `proxy.row_changed`, table `guard_thresholds` |
| `trg_wright_reply_jobs_row_changed` | `wright.reply_jobs` | AFTER INSERT; `20261120166600` | `proxy.row_changed`, table `wright_reply_jobs` |
| `trg_runtime_threads_row_changed` | `runtime.threads` | AFTER INSERT; `20261120166900` | `proxy.row_changed`, table `runtime_threads` |
| `trg_steerers_row_changed`, `trg_steerers_row_changed_update` | `steering.steerers` | AFTER INSERT OR DELETE; AFTER UPDATE when the row changed; `20261120167100` | `proxy.row_changed`, table `steerers` |
| `trg_dossier_directives_row_changed` | `memory.dossier_entries` | AFTER INSERT when `kind = 'directive'`; `20261120167200` | `proxy.row_changed`, table `dossier_directives` |
| `trg_semantic_anchors_row_changed` | `memory.semantic_items` | AFTER INSERT when `kind = 'anchor'`; `20261120167210` | `proxy.row_changed`, table `semantic_anchors` |
| `trg_eval_labels_correction_qualifications_row_changed` | `eval.labels` | AFTER INSERT, once per statement that inserted a turn `reaction` label `corrected`; `20261120167500` | `proxy.row_changed`, table `correction_qualifications` |
| `trg_turn_verdicts_correction_qualifications_row_changed` | `memory.turn_verdicts` | AFTER INSERT when `mode = 'live'`, `projected` and `reaction = 'corrected'`; `20261120167500` | `proxy.row_changed`, table `correction_qualifications` |
| `trg_session_chunk_marks_row_changed` | `memory.session_chunk_marks` | AFTER INSERT OR UPDATE OF `chunks_embedded_at`; `20261120167510` | `proxy.row_changed`, table `session_embedding_sources`, `session_id` the session's uuid |
| `trg_session_overviews_row_changed` | `sessions.sessions` | AFTER UPDATE OF `overview_generated_at` when it changed; `20261120167510` | `proxy.row_changed`, table `session_embedding_sources`, `session_id` the session's uuid |
| `trg_workspace_questions_row_changed`, `trg_workspace_questions_row_changed_update` | `workspace.questions` | AFTER INSERT; AFTER UPDATE when the row changed; `20261120166992` | `proxy.row_changed`, table `workspace_questions`, `session_id` the recipient's uuid |
| `trg_wright_repairs_row_changed`, `trg_wright_repairs_row_changed_update` | `wright.repairs` | AFTER INSERT; AFTER UPDATE OF `state` when it changed; `20261120166992` | `proxy.row_changed`, table `wright_repairs` |
| `trg_wright_followups_row_changed`, `trg_wright_followups_row_changed_update` | `wright.followups` | AFTER INSERT; AFTER UPDATE OF `state` when it changed; `20261120166992` | `proxy.row_changed`, table `wright_followups` |
| `trg_wright_followup_limits_row_changed`, `trg_wright_followup_limits_row_changed_update` | `wright.followup_limits` | AFTER INSERT; AFTER UPDATE when the row changed; `20261127090000` | `proxy.row_changed`, table `wright_followup_limits` |
| `trg_wright_engineer_limits_row_changed`, `trg_wright_engineer_limits_row_changed_update` | `wright.engineer_limits` | AFTER INSERT; AFTER UPDATE when the row changed; `20261129090000` | `proxy.row_changed`, table `wright_engineer_limits` |
| `trg_steering_enrolments_row_changed`, `trg_steering_enrolments_row_changed_update` | `steering.enrolments` | AFTER INSERT OR DELETE; AFTER UPDATE when the row changed; skipped when the session row is gone; `20261120170100` | `proxy.row_changed`, table `steering_enrolments`, `session_id` the session's uuid |
| `trg_sessions_enrolments_row_changed_delete` | `sessions.sessions` | AFTER DELETE; `20261120170100` | `proxy.row_changed`, table `steering_enrolments`, `session_id` the deleted session's uuid |
| `trg_change_generations_row_changed`, `trg_change_generations_row_changed_update` | `memory.change_generations` | AFTER INSERT; AFTER UPDATE OF `generation` when it changed; `20261120167900` | `proxy.row_changed`, table `change_generations`, `id` the generation's name |
| `trg_wright_check_runs_row_changed` | `wright.check_runs` | AFTER INSERT; `20261120167900` | `proxy.row_changed`, table `wright_check_runs` |
| `trg_request_errors_row_changed` | `requests.errors` | AFTER INSERT when the message is not `client cancelled`; `20261231211000` | `proxy.row_changed`, table `request_errors` |
| `trg_wright_problems_row_changed`, `trg_wright_problems_row_changed_update` | `wright.problems` | AFTER INSERT; AFTER UPDATE OF `state`, `healthy_at` when either changed; `20261120167900` | `proxy.row_changed`, table `wright_problems` |
| `trg_operator_turns_judge_queue_row_changed` | `memory.operator_turns` | AFTER UPDATE OF `judge_queued_at`, `judge_failure_reason`, `judge_next_attempt_at` when a turn is newly queued, or a queued turn's failure or backoff is cleared; one notice per transaction (constant payload); `20261120170500` | `proxy.row_changed`, table `judge_queue` |
| `trg_turn_facts_semantic_turn_sources_inserted`, `trg_turn_facts_semantic_turn_sources_reclassified` | `memory.turn_facts` | AFTER INSERT when `prompt_kind = 'genuine'`; AFTER UPDATE OF `prompt_kind` when a row becomes genuine; the function notifies only when the session's kind maps to `operator`; one notice per transaction (constant payload); `20261120170510`, `20261214162603` | `proxy.row_changed`, table `semantic_turn_sources` |
| `trg_sessions_semantic_turn_sources_kind` | `sessions.sessions` | AFTER UPDATE OF `kind` when the kind becomes one that maps to `operator`; the function notifies only when the session has a genuine `memory.turn_facts` row; `20261214162604` | `proxy.row_changed`, table `semantic_turn_sources` |
| `trg_dossier_entries_thread_card_busy_inserted`, `trg_dossier_entries_thread_card_busy_updated`, `trg_turn_verdicts_thread_card_busy_inserted`, `trg_session_notes_thread_card_busy_written` | `memory.dossier_entries`, `memory.turn_verdicts`, `workspace.session_notes` | a promise inserted, or its `recorded_at` / `close_recorded_at` moved, or a live verdict inserted, for a session linked to a work thread; a decision or finding with a `thread:` tag written; one notice per transaction per table; `20261120170520`, `20261120170521`, `20261120170522` | `proxy.row_changed`, table `thread_card_busy_sources` |
| `trg_session_goals_row_changed`, `trg_session_goals_row_changed_upd` | `sessions.session_goals` | AFTER INSERT OR DELETE; AFTER UPDATE OF `goal`, `next_steps`, `role`, `display_name`, `instructions` when one of them changed (a write that moves only `updated_at`, `set_by` or `goal_source` is silent); skipped when the session row is gone; `20261123110000` | `proxy.row_changed`, table `session_goals`, `session_id` the session's uuid |
| `trg_sessions_session_goals_row_changed_delete` | `sessions.sessions` | AFTER DELETE (the goal row goes by cascade after the session row, so its own trigger cannot resolve the uuid); `20261123110000` | `proxy.row_changed`, table `session_goals`, `session_id` the deleted session's uuid |
| `trg_locations_row_changed`, `trg_locations_row_changed_update`, `trg_projects_locations_row_changed` | `projects.locations`, `projects.projects` | a location inserted or deleted, or a column the checkout readers use changed (`present_at` only when it turns NULL or non-NULL); a project's `merged_into_id` or `project_uuid` changed; one notice per transaction per machine; `20261123120000` | `proxy.row_changed`, table `locations`, `id` the machine uuid (or `projects.projects`) |
| `trg_tool_uses_checkout_edits` | `tools.uses` | AFTER INSERT of an `Edit`, `Write`, `MultiEdit` or `NotebookEdit` call on an absolute `file_path`; one notice per transaction (constant payload); `20261123120000` | `proxy.row_changed`, table `checkout_edits` |
| `trg_session_registrations_row_changed`, `trg_session_registrations_row_changed_update`, `trg_rc_channels_row_changed`, `trg_rc_channels_row_changed_update`, `trg_session_facts_row_changed`, `trg_session_facts_row_changed_update` | `workspace.session_registrations`, `remote_control.channels`, `runtime.session_facts` | a registration inserted or deleted, its session, project, `cwd`, `worktree`, `registered_via`, `registered_at` or `released_at` changed, its lease shortened or renewed after it had lapsed (a renewal of a live lease sends nothing); a channel inserted or deleted, its `cse_id`, `local_session_uuid` or `session_id` changed, or a linked channel's heartbeat written after three heartbeat intervals (at least 20 s each) of silence; a facts row inserted or deleted, its `lifecycle` moving into or out of `ended`/`failed`, or its `observed_at` moving after 14 minutes of silence or moving back; `20261123140000`, `20261214162605` | `proxy.row_changed`, tables `workspace_session_registrations`, `remote_control_channels`, `runtime_session_facts`, `session_id` the session's uuid |

This table lists the triggers added or widened to wake workers, plus the first four; every table that reaches the WS feed also has a variant in `RowChangedTable` (`store/models/proxy_event.rs`). The tables whose triggers are only for workers (`lessons`, `rejudge_runs`, `guard_thresholds`, `wright_reply_jobs`, `runtime_threads`, `steerers`, `dossier_directives`, `semantic_anchors`, `correction_qualifications`, `session_embedding_sources`, `workspace_questions`, `wright_repairs`, `wright_followups`, `steering_enrolments`, `change_generations`, `wright_check_runs`, `wright_problems`, `judge_queue`, `semantic_turn_sources`, `thread_card_busy_sources`, `session_goals`, `locations`, `checkout_edits`, `workspace_session_registrations`, `remote_control_channels`, `runtime_session_facts`) publish `session_id` NULL, except `runtime_threads`, `dossier_directives`, `session_embedding_sources`, `steering_enrolments`, `session_goals` and the last three, which publish the owning session's uuid, and `workspace_questions`, which publishes the recipient's; the SPA does not read them. Their readers wait on the change feed instead of polling ([`ARCHITECTURE.md`](ARCHITECTURE.md), "Workers Wait on the Change Feed"). Each is written a few hundred times a day at most, so the commit-time NOTIFY lock is negligible.

### Fill triggers (retired in the migration squash)

The 10 fill triggers and 6 fill functions that previously back-filled `*_ref` text/UUID columns from newly
inserted bigint FKs were dropped in the clean-break squash. The Rust write path now sets bigint FK columns
directly. None of the following exist in the current schema:

`trg_agent_dispatches_fill_refs`, `trg_agent_instances_fill_session_ref`,
`trg_operator_turns_fill_session_ref`, `trg_prompt_composition_revisions_fill_composition_ref`,
`trg_prompt_compositions_fill_system_prompt_ref`, `trg_request_deltas_fill_session_ref`,
`trg_request_messages_fill_message_ref`, `trg_requests_fill_session_ref`,
`trg_response_stream_chunks_fill_session_ref`, `trg_tool_results_fill_tool_use_ref`.

---

## FK Cycle and Trailing ALTER TABLE Block

Three FKs cannot be declared inline because of schema dependency ordering or a true cycle:

1. **`requests.requests.agent_instance_id → agents.instances(id)` ON DELETE SET NULL** — part of the
   true FK cycle: `requests → agent_instances → agent_dispatches → tool_uses → requests`. No table-creation
   order resolves it.

2. **`requests.system_prompts.override_id → overrides.overrides(id)`** — forward edge: the `requests`
   schema block is created before the `overrides` block.

3. **`requests.requests.operator_turn_id → memory.operator_turns(id)` ON DELETE SET NULL** — forward edge:
   the `requests` block is created before the `memory` block. `operator_turn_id` is the canonical
   turn-membership fact; the capture write decides the turn in the same transaction that INSERTs the request.

All three constraints are fully enforced at runtime. The deferral is a DDL-ordering device only. The exception is the pair `requests_operator_turn_id_fkey` and `requests_agent_instance_id_fkey`: migration `20261229100000_requests_turn_and_instance_fk_deferred.sql` made them `DEFERRABLE INITIALLY DEFERRED`, so `record_request` can INSERT the request before the turn or agent instance it names, in the same transaction; they are checked at commit.

## Semantic context (JC20)

Migration `20260925000400_semantic_context.sql`.

- `memory.semantic_embedders`: one row per embedding space: `embedder_key` (unique, plain text), model, dim, chunk size, prefix version, `urls_seen`, `canary_version`, `canary_vectors` (the eight canary vectors whole), `status` (`current` or `retired`, one current), `first_seen_at`, `last_checked_at`, `copy_valid_from` and `copy_verify` (set together by `mike semantic embedders verify`).
- `memory.semantic_items`: one embedded text per row: `kind` (`turn_prompt`, `turn_ending`, `directive`, `anchor`), session and turn (cascading, NULL for anchors), project, request, `origin_session_uuid` and `origin_turn_id` (anchors), `source_ref`, `pattern` (anchors), `text` (exactly what was embedded, whole), `embedding vector(768)`, `embedder_key`, `vector_source` (`chunk_copy`, `embedded`, `member_copy`), `builder_version`, `effective_at`, `recorded_at`, `data`. Unique on `(kind, source_ref, embedder_key, builder_version)`; HNSW on `embedding`.
- `memory.semantic_floors`: append-only chance floors per `(embedder_key, pair, quantile)` with p50, p95, p99, p99.9, `n_pairs`, the sample, and `status` (`in_force`, `monitoring`, `insufficient`).
- `memory.pattern_candidates`: groups of untagged corrections with every member id, a medoid, `status` (`open`, `named`, `dismissed`, `superseded`) and the operator's decision.
- `memory.pattern_assignments`: the tagger's output per qualified correction: `pattern` (NULL = unassigned), score, similarity, top three anchors, runner-up, margin, `qualification` and its reference, floor id and versions.
- `eval.embedding_drift`: one row per day, stream (`prompt`, `ending`, `correction`), embedder key and drift version: counts, distance, z, prior statistics and `status` (`scored`, `warming`, `too_few_items`).
- `idx_turn_facts_next_genuine_turn` on `memory.turn_facts (next_genuine_turn_id)`.

The migration adds `embedding_drift` to `eval.alarms.kind` and `semantic_context` (on) to `config.feature_toggles`.
