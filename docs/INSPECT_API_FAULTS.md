---
title: Faults found in the inspect API and the MCP bridge, not fixed
status: active
created: 2026-12-23
updated: 2026-12-25
summary: What the hunt of 2026-12-23 found and left, with a test where there is one, and what was tried and held.
---

# Faults found and left

The tests are on branch `claude/working-rules-doc-r7epmg` (no pull request). Each was run again on main of 2026-12-25 (`41c6de33f`) and still fails for the reason given.

#922 to #927 fixed six faults and are merged. The worst one that was listed here, mail claimed but not sent before a restart, was fixed by #940; its test passed on that main and is removed.

## What the part promises, and what became of it

| Promise (from `docs/MCP_BRIDGE.md`, the tool descriptions and the rules) | Broken by |
|---|---|
| A restart or outage of mike only pauses the channel; no mail is lost or sent twice | #922, #940 (both merged) |
| An answer that is not whole says so | #923, #926 (both merged), fault 1 and the cut lists below |
| A filter filters, and an unknown name is an error | #924 (merged), the ignored values below |
| `what_changed` says whether the check ran after your last change, and leaves out no change by others | #925, #926 (both merged), fault 5 |
| `wait_for` wakes the session when the condition holds or its deadline passes | #927 (merged) |
| A failed read is an error, not an empty or usual answer | faults 2, 3 and 7, the $0 and zero tokens below |
| What the list shows can be opened | fault 4 |

## Shown by a failing test, worst first

1. **A search for one kind of knowledge finds nothing behind 200 nearer pieces of other kinds.** `kind=` is applied after the nearest 200 were taken. `project_knowledge/semantic.sql`. Test: `rerank_passages_tests.rs`, `semantic_hits_of_one_kind_are_found_behind_200_nearer_chunks_of_another`.
2. **The request list answers 200 with an empty list when its query failed.** It looks like "no requests". Test: `request_list_db_error_tests.rs`.
3. **The settings page and API show the built-in defaults when the settings cannot be read.** `settings_01_machine.rs`. Test: `settings_db_error_tests.rs`.
4. **A request that is still running is "not found"** in its response body and its summary, though the list shows it. Test: `running_request_reads_tests.rs` (two tests).
5. **`what_changed` with `since=<commit>` never finds a commit.** The watcher stores the hash in `detail.sha`, the reader looks in `after_sha`. An error, not a wrong answer. Test: `since_commit_tests.rs`.
6. **`list_file_writes` counts edits that failed** as changed lines. `NotebookEdit` never appears. `file_writes.rs`. Test: `failed_edit_tests.rs`.
7. **The health page keeps the database as down after a restart**, although it is up. `health/capture_outage.rs`, `health/database_row.rs`. Test: `database_row_restart_tests.rs`.

## Read in the code only, no test, so not counted as faults

Wrong or lost data
- A condition whose time came is marked as fired before its action; a kill between the two loses the action (`conditions/worker.rs`).
- Two people changing Wright's checks at once undo each other (`wright/checks.rs`).
- After a failed reload the old prompt stays in use without a word (`prompts_02.rs`, `prompts_03.rs`).
- Importing a prompt composition drops its `notes` (`prompts_04.rs`).
- A check that runs while the session edits is called newer than the edit (`change_record/answers/mine.rs`).
- `uncommitted` in `what_changed` looks at the newest 3,000 changes of everybody (`open_changes.sql`), and the news about a task at the newest 200 (`answers/tail.rs`).
- Mail put into a prompt loses its sender's name (`steerer/stage/unqueued_mail.rs`).
- A silent fleet seat with unread mail is never woken in one path (`launch/fleet/wake.rs`), and unread channel mail is missing from inbox counts.

Answers that look right and are not
- A failed spend query shows as $0 for five minutes (`mike-features/src/api/usage.rs`).
- `get_session` shows zero tokens when its token query failed.
- `recall_similar_turns` with `detail=full` always gives request numbers 0 and no source of the outcome (`recall_turns.rs`).
- `list_requests` shows running requests outside the asked dates and over the limit.
- `order=recent` says that there is no more when its pool was cut (`project_knowledge/recent.rs`).
- Invalid values are ignored without a word: `outcome` in `list_operator_turns`, a date in `list_prompt_anomalies`, unknown parameters everywhere.
- File writes of one project also list calls of other projects; workflow runs are matched by time only.

Lists that are cut and do not say so
- `list_sessions`, `list_operator_turns`, `list_corrected_turns`, `list_agent_dispatches`, session notes (100), `GET /api/launches` (200), `list_conditions` (50 or 200), `list_fleets` (50), `get_fleet_changes` (100), `GET /api/wright/causes` (50), `diagnostic_findings` (50), `get_session_operator_turns` (1000), `proxy://sessions` (50 rows, 7 days).
- `select` with a pointer that leaves out the tool's name, on an empty list, gives no window note.

Clients during a restart
- The report that a seat has its tools is given up after 2 s; the seat is started again after 180 s (`seat_health.rs`).
- The pages' WebSocket gives up after about 15 s. That belongs to the pages.

## Tried, and it held

- The MCP client without a timeout; the 30 s limit; ETags of the answer poll; two in-band claims of one mail at once; a registration that is cut off; questions that are answered at the same moment.
- Paging of the configuration history, knowledge by relevance, session flow, interjections, Wright's lists, project review and work threads.
- Edits of filter rules, content search, health liveness, cache breaks, the evaluation, dossier, state, client state and database cost routes.
- Documented or pinned by a test as they are: `list_sessions` answers `[]` without a database, and `list_session_tool_uses` is empty for an unknown session.
