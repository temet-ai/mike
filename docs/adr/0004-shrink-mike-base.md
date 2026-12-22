---
title: Shrink mike-base to the code every crate needs
status: active
created: 2026-12-22
updated: 2026-12-22
summary: 67 of the last 82 merges that changed Rust also changed crates/mike-base, and one changed line there recompiles every crate. Step 1 moves the code that writes a captured request into a new crate, mike-capture, and is the only step decided. Twelve further steps are worked out but not scheduled, because incremental builds (#843) removed most of the cost they would save; they are to be decided again on figures measured with incremental builds.
---

# ADR 0004 — Shrink mike-base to the code every crate needs

**Status: step 1 is decided and built, in the pull request that adds this record. Steps 2 to
13 are not scheduled. Do not start one of them from this record.**

All 13 steps together take about a ninth off the mean build of a merge that compiles from
scratch (129 of 1,186 seconds; steps 2 to 13 are 118 of them). Since #843, an edit in a
checkout that has been built before compiles incrementally, and that took away most of the
cost they were planned to save. Whether to do any of them is to be decided again, on figures
measured with incremental builds. The first such figures are in
[What it is worth](#what-it-is-worth), and
[A cut that would save more](#a-cut-that-would-save-more) says what they point to instead.

It continues [ADR 0002](0002-split-crate-mike.md), which split one crate into eight, and
follows the table ownership of [ADR 0003](0003-schema-per-crate.md).

The plan is a file, [`0004-base-homes.json`](0004-base-homes.json): every production file
that leaves `mike-base`, the crate it goes to and the step that moves it.
`scripts/base-replay` replays the real merges of `main` against that file. Every share in
this record comes from it, counted back from `5aa2d7dc` (22 December 2026).

## What happens today

mike is about 949,000 lines of Rust. `crates/mike-base` is 152,000 of them (92,000
production, the rest tests), and seven other mike crates depend on it, directly or through
each other. Cargo recompiles every crate that depends on a changed one, so a change to
`mike-base` recompiles all of them.

**It is changed in most merges.** Out of the last 82 merges that changed Rust:

| | Last 82 | Last 200 |
|---|---|---|
| change any file under `crates/mike-base` | 67 | 132 |
| change one that is not a database migration | 64 | 119 |
| change code its dependents compile, so everything recompiles | 59 | 111 |

A migration sits in the `mike-base` directory but recompiles only `crates/mike` since #837,
so the rest of this record leaves migrations out: the figure to beat is **64 of 82**, and
**59 of 82** for merges that recompile everything.

**What one changed line costs.** One word changed in a log message in
`request_write_orchestrator.rs`, then `cargo test --workspace --no-run` on 4 CPUs. The same
nine crates compile in both rows. What differs is whether the compiler can reuse what it saved
from the last build:

| | Wait | Compiler runs added up |
|---|---|---|
| From scratch | 9 min 26 s | 1,344 s |
| Incremental: the second edit in a checkout that was already built | 1 min 51 s | 312 s |

Since #843, `scripts/cx` builds the second way after the first build in a checkout. The second
row is the best case: one line, straight after another build. The first build after a break was
slower every time here, although the compiler's saved work was there: 9 min 26 s for the
one-word edit of the first row, 3 min 24 s after taking in #837, and 9 min 37 s after taking in
#839, #840 and #843. A first build of the whole workspace takes 9 min 17 s, so the first row
stands here for the cost from scratch. Why the saved work was not used was not found.

**The changes are spread out.** `mike-base` has 291 modules. A merge that changes it
usually changes several: 14 of the 82 changed one module, 27 changed two to six, and
6 changed more than twenty. The modules most often changed together (out of 200) are
`llm/decisions` with `llm/openrouter` (6), `project_state` with `session_tree` and with
`workspace` (5 each), `mike_state` with `persistence/state` (5), and `request_snapshot`
with `request_write_orchestrator` (5). No single module, and no single pair, accounts for
much; that is why the plan has many steps.

### Three kinds of code

"Busy" means changed in at least 4 of the last 200 merges. "Shared" means used directly by
at least 5 of the 7 crates above.

| Kind | Modules | Lines | Changed in (of 82) | Examples: merges of 82 / of 200, crates that use it |
|---|---|---|---|---|
| Quiet and shared: the real core | 19 | 5,700 | 9 | `llm/usage` 2/2, 5 crates; `persistence/session_machine` 2/2, 6; `change_feed` 3/3, 6; `settings` registry 2/3, 6 |
| Busy, belongs to one feature or a neighbouring few | 21 | 11,800 | 39 | `request_write_orchestrator` 8/9, 0 crates; `held_blocks` 5/9, 3; `lesson_cache` 7/9, 3; `llm/side_call` 6/7, 2; `extract/request` 5/10, 2; `scoped_work` 6/6, 3 |
| Busy and really shared | 20 | 26,800 | 37 | `project_state` 11/11, 6 crates; `llm/decisions` 9/14, 6; `llm/openrouter` 8/10, 5; `session_state` 8/8, 6; `workspace` 8/8, 5; `store/models` 3/13, 6 |

The other 231 modules (47,500 lines) are quiet and used by fewer than five crates. They
rarely cause a rebuild, but they are recompiled by every one.

A module that is busy and shared is not shared as a whole. Of `llm/openrouter`, `mike-fleet`
needs a client it can ask for a verdict, and nothing about retries, streaming or model
names, which is what the merges change. Most of the plan is that observation, applied to
each busy module.

## Decision

### The crates

| Crate | What it owns after the plan | Production lines from `mike-base` |
|---|---|---|
| `mike-base` | What every crate needs: the database handle, the request, session and project types, the in-memory request store, configuration loading and the settings registry, session and project reads, the decision and usage types of LLM calls, metrics | 36,500 stay |
| `mike-capture` (**new**) | Writing what the proxy captured into the database, and keeping those rows right: the request writer, turn boundaries, requests still held, session placement, repairs and backfills | 14,800 |
| `mike-features` | LLM clients and their limits, request parsing and rewriting, held blocks, settings metadata, machine state | 28,800 |
| `mike-knowledge` | Turn search and embeddings, worker roles and leases, web helpers that the crates below it do not use | 9,000 |
| `mike-lessons` | The lesson cache and lesson shapes | 2,200 |
| `mike` | Settings only the server reads | 500 |

`mike-setup` came out of `crates/mike` in #844, after the figures here were measured, and
`mike-wright` is being taken out in separate work. Only `mike` depends on them, and this plan
does not touch their code.

An arrow means "depends on":

```
mike ──► mike-capture ───────────────────────────────────────────────► mike-base
  ├────► mike-setup, mike-wright ──► the crates they use
  ├────► mike-fleet ──────────────────────────► mike-launch ──► mike-runtime ──► mike-base
  └────► mike-lessons ──► mike-features ──► mike-knowledge ──► mike-launch
```

**One new crate, for one reason.** `mike-capture` sits beside the long chain, so changing
it recompiles only itself, `mike` and `mike-mcp`. Only `mike` may depend on it, in tests as
well as in code: a dev-dependency from `mike-features` would put the features tests back
into every capture change. Everything else goes to a crate that exists.

### What it is worth

The 82 and 200 merges, replayed against the plan. The last two columns of each half are the
mean compile time a merge costs, in seconds added up over the compiler runs. Rebuilding
everything is about 1,350 s from scratch and 312 s incrementally.

| | Last 82: change it | recompile all | from scratch | incremental | Last 200: change it | recompile all | from scratch | incremental |
|---|---|---|---|---|---|---|---|---|
| Today | 64 | 59 | 1,186 s (88%) | 276 s (88%) | 119 | 111 | 1,068 s (79%) | 249 s (80%) |
| After step 1, as built | 62 | 58 | 1,175 s (87%) | 274 s (88%) | 115 | 110 | 1,063 s (79%) | 248 s (79%) |
| After all 13 steps | **39 (48%)** | **34 (41%)** | 1,057 s (78%) | 248 s (79%) | **67 (34%)** | **60 (30%)** | 951 s (71%) | 224 s (72%) |

Step 1 as planned would have left 57 merges that recompile everything, and saved 21 s from
scratch instead of 12 s. The merge that makes the difference (#792) changed only a test
fixture, and `mike-capture`'s tests now use that fixture too, so a change to it recompiles
the test build of every crate.

Counting migrations too, the way the 67 was counted, 58 of 82 merges would still put a
file in the `mike-base` directory, because 48 of the 82 add a migration.

Read the build columns with care. **The share of merges falls by more than a third; the mean
build falls by about a tenth**, in both kinds of build. Incrementally that is 29 s, added up
over the compiler runs: 2.6 s from step 1 and 26 s from the other twelve together. Most merges
also change `mike-features` or `mike-launch`, which have long chains of their own: if a change
to `mike-base` had cost nothing at all, the mean would still be 801 s from scratch and 186 s
incrementally. That is why steps 2 to 13 are not scheduled.

The gain a person notices is in the edit-and-test loop of the code that moved. The second
one-line edit in the same checkout, building the tests of that crate and running one of them:

| Edit in | Wait |
|---|---|
| `mike-features` | 23 s |
| `mike-base` | 36 s |
| `mike` | 57 s |
| `mike-capture`, after step 1, the same line as the `mike-base` row | 3.5 s |

The variants here and under [Rejected](#rejected) were compared on the plan before step 1 was
built, when it came to 1,038 s after all 13 steps. If `mike-fleet` is removed, the counts do
not change and both builds get cheaper: a mean of 1,038 s today and 921 s after the plan. With
`mike-setup` and `mike-wright` split out of `mike`, 1,163 s and 1,003 s. (All four are builds
from scratch.)

### A cut that would save more

With incremental builds the expensive crate is `crates/mike`, not `mike-base`
(`scripts/base-replay --crates`, last 82 merges, before step 1):

| Crate | Merges that change it | that rebuild it | One incremental rebuild | Mean per merge |
|---|---|---|---|---|
| `mike`, with `mike-mcp` | 51 | 81 | 131 s | 129 s |
| `mike-features` | 44 | 70 | 54 s | 46 s |
| `mike-base` | 64 | 64 | 42 s | 33 s |
| `mike-fleet` | 15 | 63 | 29 s | 22 s |
| `mike-lessons` | 34 | 75 | 19 s | 18 s |
| `mike-launch` | 24 | 61 | 20 s | 15 s |
| `mike-knowledge` | 19 | 65 | 11 s | 9 s |
| `mike-runtime` | 3 | 59 | 6 s | 4 s |

Of the 121 s that `mike` itself takes, 60 s go into the test programs under `crates/mike/tests`.
Each one that contains the `mike` library takes about 3 s to link, however small it is:
`release_preflight` has 17 lines and takes 3.2 s, `reminder_on_token` has 253 and takes 3.1 s.

**The cut is to move the tests of six small programs into `integration`:** `cli`, `schema`,
`release_contracts`, `release_preflight`, `reminder_on_token` and `doctor_database_contracts`,
3,200 lines in all. That removes six links, about 18 s in 81 of 82 merges. The best of the 13
steps saves 4.5 s and steps 2 to 13 together save 26 s. It moves no production code and needs
no crate and no trait.

Since #844, `release_preflight` belongs to `mike-setup`. Five are left in `crates/mike`, about
15 s.

This is an estimate from the measured link times, and it is compiler time added up. The
programs link four at a time at the end of the build, so the wait would fall by about 5 s.
Check before doing it: `.config/nextest.toml` picks the quick tests by program name,
`doctor_database_contracts` is only built with `test-seams`, and scripts may name a program.

**No cut inside `mike-launch` or `mike-features` comes close.** For each crate a search looked
for the files that could leave it and sit beside the chain, the way `mike-capture` does, and
weighed the build time saved against the references to cut. The best sets found save 2.5 s a
merge for `mike-launch` (84 files, 83 references to cut), 2.3 s for `mike-features` (390 files,
11 references), 1.3 s for `mike-knowledge`, 0.7 s for `mike-runtime` and nothing for `mike-fleet`
and `mike-lessons`, which already sit at the top. The figures are the better of the last 82 and
the last 200 merges. The reason is the one that limits this plan: of the last 82 merges, 41
change production code in `mike-features`, and only 10 of those stay within such a set.

## The hard parts

**The database handle.** `PersistHandle` stays in `mike-base`: it is the pools and a few
caches. The queries hung on it leave with their owner, in one of three ways that the code
already uses.

1. *Queries a higher crate runs.* The crate defines a small type that borrows the handle
   and holds the queries, and a one-method trait to reach it: `persist.capture_rows().record_request(…)`.
   This is ADR 0002's repository accessor.
2. *Memory that lives as long as the handle.* `persist.memo::<T>()` returns one `T` per
   handle, for any type. A crate keeps its cache there and `PersistHandle` needs no field
   for it.
3. *`mike-base` needs something a higher crate does.* `mike-base` declares a trait with
   exactly the calls it makes and keeps the installed implementation in a memo.
   `NewSessionHook` works this way, and step 1 adds `RequestWriter`.

**Types used by the wire format and by SQL.** A type stays in `mike-base` when two crates
that cannot see each other both name it. `InterceptedRequest` does: the proxy fills it and
`mike-capture` writes it. The functions around it do not have to stay. Parsing goes up to
`mike-features`; the row builders and the SQL go to `mike-capture`; and a value that SQL
needs from parsing, such as who wrote a prompt, is worked out by the proxy and carried on
the request instead of being worked out again by the writer.

**Cycles.** The files that leave are held by 338 references from code that stays below
them, in 185 pairs of files. (A reference is one use of one name in one file.) They come
down to a few kinds:

| Kind | References | What cuts it |
|---|---|---|
| A lower crate asks an LLM a question (`mike-launch`, `mike-fleet`, `llm/decisions`) | 98 | A `SideCalls` trait in `mike-base` with "ask", "ask for a verdict" and "which model answers"; `mike-features` implements it |
| Code registers, places or classifies a session | 75 | The few answer types stay (`SessionPlace`, `RequestPlace`, `StoredKind`); the work is a trait `mike-capture` implements |
| The store, the proxy and the shutdown path hand over a request in progress | 38 | `RequestWriter` from step 1, which gains the calls that hold and release a request in step 5 |
| Workers ask for a role, a lease or what this machine can do | 31 | The role's name and the answer types stay; the rules move |
| Stored rows are read with a parser that moved up | 27 | The small text rules stay in `mike-base`; the proxy carries the rest on the request |
| The state store loads the lessons a session holds | 27 | The lessons crate registers its own memo loader |
| Turn search is told a turn needs embedding | 19 | A note in a memo on the handle, which the embedding worker already takes |
| One settings list names every feature's entries | 13 | Each owner registers its entries, as ADR 0002's S7 describes |
| Constants and small functions | 10 | Move down, or to the one caller |

**sqlx's offline data.** `.sqlx/` is one directory at the workspace root and each file is
named by a hash of the query text, so moving Rust code leaves it as it is. `query_file!`
paths are relative to the crate, so a `.sql` file moves to the same path in the new crate
and the macro line does not change. Step 1 is an example of both: it changes no `.sqlx` file.

**Test fixtures.** `TestDb` and the seed helpers stay in `mike-base` behind `test-seams`.
A test moves with the code it tests. A test that only needs a stored request, in a crate
below `mike-capture`'s users, seeds the row with SQL through `test_support`; a test that
needs both a feature and the real writer goes to `crates/mike/src/cross_crate_tests`, where
such tests already live.

**Feature toggles and configuration.** `FeatureToggles` stays whole. It is a struct of 57
booleans that all the crates read, and it was changed in 1 of the last 82 merges and 7 of 200,
so splitting it would save almost nothing. Settings are different (19 of 200): their
descriptions, checks and overrides move to the crate that reads them, by the registration
that `mike-lessons`, `mike-launch` and `mike-knowledge` already use.

## The steps

**Only step 1 is decided. Steps 2 to 13 are not scheduled:** the table keeps what was worked
out, for whoever decides again. Before starting one, measure again with incremental builds
and compare it with [the cut that would save more](#a-cut-that-would-save-more).

Each step would be one pull request that leaves `main` working and is worth having alone.
They were ordered by what the replay said was the largest saving available at that point, so a
saving depends on the steps before it. The last two columns were worked out again on the tree
with step 1 in it. The files of each step are in
[`0004-base-homes.json`](0004-base-homes.json).

| # | Step | Main files (under `crates/mike-base/src`) | Goes to | Lines | References to cut | Merges of 82 that change / recompile `mike-base` | Mean build saved per merge, from scratch / incremental |
|---|---|---|---|---|---|---|---|
| 1 | Capture writer | `store/persistence/{request_write*, request_record*, request_snapshot*, request_admission, turn_lifecycle, agent_instance_capture}` | `mike-capture` | 3,400 | 32 | 62 / 58 | 12 s / 2.6 s |
| 2 | Lessons and held blocks | `lesson_cache`, `lesson_shape`, `held_blocks` | `mike-lessons`, `mike-features` | 2,500 | 34 | 59 / 55 | 16 s / 3.7 s |
| 3 | Settings by owner | `settings/meta_*`, `settings/overlay_apply*`, `config/overrides*` | the crate that reads each | 6,700 | 16 | 58 / 54 | 9 s / 2.0 s |
| 4 | LLM clients | `llm/{openrouter, side_call, claude, codex, agy, limiter, budget, key}`, `anthropic_cli` | `mike-features` | 10,400 | 124 | 56 / 52 | 11 s / 2.4 s |
| 5 | Requests in progress | `store/{updater, request_stub, held_requests, placement_held, terminal_snapshot}`, `in_flight` | `mike-features`, `mike-capture` | 3,300 | 16 | 55 / 51 | 5 s / 1.1 s |
| 6 | Placing sessions | `store/persistence/{project_state/*, session_tree, location_*}`, `workspace` | `mike-capture` | 3,000 | 60 | 53 / 48 | 15 s / 3.3 s |
| 7 | Worker roles | `worker_roles`, `store/persistence/{worker_leases, scoped_work}`, `client_takes` | `mike-knowledge`, `mike-features` | 1,900 | 20 | 49 / 44 | 20 s / 4.5 s |
| 8 | Wire and extraction | `wire`, `extract`, `sse`, `conversation` | `mike-features` | 5,200 | 28 | 47 / 41 | 8 s / 1.8 s |
| 9 | Turn search | `store/persistence/{operator_turns, content_search}`, `analysis/embeddings` | `mike-knowledge` | 3,500 | 12 | 44 / 38 | 13 s / 2.8 s |
| 10 | Upkeep of stored rows | `store/persistence/{*_backfill, *_repair, sent_content, messages}` | `mike-capture` | 6,600 | none new | 43 / 37 | 4 s / 0.8 s |
| 11 | Session state | `session_state`, `store/persistence/session_state` | `mike-capture` | 700 | 20 | 42 / 36 | 9 s / 2.0 s |
| 12 | Machine state | `machine_state`, `mike_state`, `store/persistence/state` | `mike-features`, `mike-knowledge` | 3,100 | none new | 40 / 35 | 5 s / 1.0 s |
| 13 | What is left | `resolvers`, `agents`, `metrics`, `web_base` and other small modules | `mike-features`, `mike-knowledge` | 5,000 | none new | 39 / 34 | 3 s / 0.6 s |

**The check for every step** is the same three things:

- `scripts/base-replay`: its first line ("as it stands") has the counts of the row above. The
  seconds move with the size of `main`: with #844 merged they are 3 to 5% lower.
- One changed line in the code that moved, before and after, as measured for step 1.
- `cargo fmt --check`, `scripts/lint-rust` and the tests of the crates it changed, and
  `scripts/crate-plan --check`, whose line on package dependencies must say PASS. (Its count
  of references between target crates was over its limit before this record: 498 against 321.)

**Work in progress elsewhere.** Step 1 avoids all of it. The others wait for, or go around:

- Step 2: #729 and #570, which change `mike-lessons` and `mike-knowledge`.
- Step 8: #706, which changes `wire`.
- Steps 6 and 11: #695, which adds who started a session to `session_state` and changes
  `session_tree/admit.rs` and the workspace roster. Its columns belong to `session_state`,
  which moves last but two and as a whole, so nothing it adds has to be undone.
- Removing `mike-fleet` blocks no step and is blocked by none. It takes away 24 of the 338
  references, most of them in step 4, so step 4 gets smaller if the removal lands first.

### Step 1 as built

The same changed line in `request_write_orchestrator.rs`, before and after the move. Both are
the second edit in a checkout already built, one run each, on `1a6eb1b1`:

| | Before, in `mike-base` | After, in `mike-capture` |
|---|---|---|
| Crates recompiled | 9: `mike-base`, `mike-runtime`, `mike-launch`, `mike-knowledge`, `mike-fleet`, `mike-features`, `mike-lessons`, `mike`, `mike-mcp` | 3: `mike-capture`, `mike`, `mike-mcp` |
| `cargo test --workspace --no-run` | 111 s | 58 s |
| Compiler runs added up | 312 s | 139 s |
| Tests of its own crate built, and one run | 36 s | 3.5 s |
| Compiler runs added up, from scratch | 1,344 s | 655 s |

The last row is from the slow first builds described at the top, not from the second edit.

- **The seam.** `RequestWriter` (`store/persistence/request_writer.rs` in `mike-base`) has the
  two calls the request store makes: admit the session, and record the request.
  `mike-capture` implements it, and `proxy_router` in `crates/mike` installs it on the
  database handle, so every server that can take a request has a writer.
- **What stayed.** `request_ids.rs` hands out request ids and numbers to readers as well, and
  the totals of a turn are also needed by the judges, so both stay in `mike-base`.
- **Tests.** The writer's tests moved with it. Tests of `mike-base` code that need a real
  writer are in `mike-capture`'s `cross_crate_tests`; four files that need a feature as well
  are in `crates/mike`'s. Two test helpers in `mike-launch` and one in `mike-features` now
  seed their request row with SQL. No test was dropped.
- **The older write path.** Since #758 only tests call `insert_request_initial`. It moved with
  the writer and is now compiled only for tests, in `request_write_test_seams.rs`. About 90 test
  calls still write their rows through it and not the way `mike serve` does.
- `.sqlx/` did not change, and `scripts/crate-plan` counts no reference more than before.

## What it costs

- **Calls through a trait.** The request writer is reached through one pointer. It is one
  indirect call per captured request, next to several database round trips.
- **A crate can be missing at run time.** If no writer is installed, a request cannot be
  recorded. `mike serve` installs it before it opens a port, and without it a write returns
  an error that `/api/health` counts under unrecorded captures.
- **One more crate** to keep in the crate map, the test tiers and `AGENTS.md`.
- **Branches in progress** that edit a moved file have to follow it. Git follows the
  rename; the steps are small so that few branches meet one.

## Rejected

| Alternative | Why not |
|---|---|
| Move to `mike-launch` or `mike-runtime` whatever they can hold | It takes the share down to 35 of 82 on paper, with the same mean build as this plan. Every other crate depends on those two as well, so the lower share would mean nothing. |
| Move only code that nothing below holds, with no traits | 63,000 lines could move and 42 of 82 merges would still change `mike-base`, but the mean build falls only from 88% to 86%: 40,000 of the lines land in `mike-runtime` and `mike-launch`, for the same reason. |
| Put the capture writer in `crates/mike`, no new crate | It costs 3 s a merge more for step 1 and 12 s more for the whole plan, and its tests would compile with the 300,000 lines of `mike`. |
| Put the capture writer in `mike-features` | Every capture change would still recompile features and lessons, which costs 10 s a merge more, half of what the step saves. |
| A new crate for the LLM clients, another for the wire format | `mike-features` is already the lowest crate that needs them. A crate between it and `mike-knowledge` saves about one more point of the mean build in the replay. |
| Split `mike-base` by layer (types, database, LLM) | The layers would sit on each other, and the busy modules are in all three. A merge would still change one that everything depends on. |
| Wait for Cargo to skip crates whose interface did not change | Stable Cargo 1.100 has no such option. |
| Split `FeatureToggles` | 1 of 82 merges changes it. |

## How the numbers were made

- **Merges** are the first-parent commits of `main` that changed a `.rs` file. A file that
  was renamed later counts at its place today. A change that only edits the module list of a
  `mod.rs` counts for the module it names. A changed test counts as a change to `mike-base`,
  but not as one that recompiles the crates above.
- **References** come from rust-analyzer's index of the whole workspace, so a name reached
  through a re-export counts where it is defined. The plan was found by a search that weighed
  each reference to cut against the build time it saves, and was then tidied by hand so that
  a module goes to one place where possible.
- **Build seconds** are estimates from lines. Each crate has two rates per 1,000 lines, one
  from scratch and one for the second one-line edit, each from one run of `cargo --timings`
  (`seconds_per_1000_lines` in the plan). They are good for comparing layouts, not for
  predicting one build. The incremental rate is the best case for a merge.
- **The search for a better cut** used the same index and the same replay. It counted
  production changes only.
