---
title: Why mike-base is not being split
status: active
created: 2026-12-22
updated: 2026-12-24
summary: crates/mike-base is not being split. 64 of the last 82 merges that changed Rust change it and 59 of them recompile every crate, but a 13-step split would take only 29 s off the 276 s of incremental compile time a merge costs, and its first step, which was built and measured, 2.6 s. This records the measurements, what each step would save, and what would have to change for a split to be worth doing.
---

# ADR 0004 — Why mike-base is not being split

**Status: decided. `crates/mike-base` is not being split.** Most merges change it, and one
changed line in it recompiles every crate. But most of those merges also change a crate above
it, so moving code out saves little: all 13 steps of the plan below would take 29 s off the
276 s of compile time a merge costs with incremental builds, and the best single step 4.5 s.

The first step was built and measured before this was decided. It moved the code that writes a
captured request, 3,400 lines, into a crate of its own. A merge would have cost 274 s in place
of 276 s. For that, mike would have had one more crate, a trait between the request store and
the writer, and a new way for a write to fail: a server started without a writer installed.
That is not worth 2.6 s, so the code was not taken.

The code, the plan file by file and the script that replays past merges against it are on the
branch `claude/mike-base-split-full` (commit `090705ac0`, also in the history of pull request
#855). Every test job passed on it.

This record continues [ADR 0002](0002-split-crate-mike.md), which split crate mike into the
crates of today.

## What happens today

All figures are from `main` at `5aa2d7dc` to `1a6eb1b1`, 22 December 2026. mike was about 949,000
lines of Rust, 152,000 of them in `mike-base` (92,000 production, the rest tests). Eight other
crates depend on it, directly or through each other, and Cargo recompiles every crate that
depends on a changed one.

**It is changed in most merges.** Out of the last merges that changed Rust:

| | Last 82 | Last 200 |
|---|---|---|
| change any file under `crates/mike-base` | 67 | 132 |
| change one that is not a database migration | 64 | 119 |
| change code its dependents compile, so everything recompiles | 59 | 111 |

A migration recompiles only `crates/mike` since #837, so the rest of this record leaves
migrations out.

**What one changed line costs.** One word changed in a log message in
`request_write_orchestrator.rs`, then `cargo test --workspace --no-run` on 4 CPUs. The same nine
crates compile in both rows. What differs is whether the compiler can reuse what it saved from
the last build:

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

**The edit-and-test loop.** The second one-line edit in the same checkout, building the tests of
that crate and running one of them: `mike-features` 23 s, `mike-base` 36 s, `mike` 57 s.

**The changes are spread out.** `mike-base` has 291 modules, and a merge that changes it usually
changes several: 14 of the 82 changed one module, 27 changed two to six, and 6 changed more than
twenty. No single module, and no single pair, accounts for much.

### Three kinds of code

"Busy" means changed in at least 4 of the last 200 merges. "Shared" means used directly by at
least 5 of the 7 crates above.

| Kind | Modules | Lines | Changed in (of 82) | Examples: merges of 82 / of 200, crates that use it |
|---|---|---|---|---|
| Quiet and shared: the real core | 19 | 5,700 | 9 | `llm/usage` 2/2, 5 crates; `persistence/session_machine` 2/2, 6; `change_feed` 3/3, 6; `settings` registry 2/3, 6 |
| Busy, belongs to one feature or a neighbouring few | 21 | 11,800 | 39 | `request_write_orchestrator` 8/9, 0 crates; `held_blocks` 5/9, 3; `lesson_cache` 7/9, 3; `llm/side_call` 6/7, 2; `extract/request` 5/10, 2; `scoped_work` 6/6, 3 |
| Busy and really shared | 20 | 26,800 | 37 | `project_state` 11/11, 6 crates; `llm/decisions` 9/14, 6; `llm/openrouter` 8/10, 5; `session_state` 8/8, 6; `workspace` 8/8, 5; `store/models` 3/13, 6 |

The other 231 modules (47,500 lines) are quiet and used by fewer than five crates. They rarely
cause a rebuild, but they are recompiled by every one.

## What a split would save

The plan moves 55,000 of the 92,000 production lines out of `mike-base`: into `mike-features`,
`mike-knowledge` and `mike-lessons`, and into one new crate that only `crates/mike` would depend
on. The last merges were replayed against it. "Mean build" is the compile time a merge costs, in
seconds added up over the compiler runs:

| | Last 82: change `mike-base` | recompile everything | mean build from scratch | mean build incremental | Last 200: change `mike-base` | recompile everything | mean build from scratch | mean build incremental |
|---|---|---|---|---|---|---|---|---|
| Today | 64 | 59 | 1,186 s | 276 s | 119 | 111 | 1,068 s | 249 s |
| After step 1, as built | 62 | 58 | 1,175 s | 274 s | 115 | 110 | 1,063 s | 248 s |
| After all 13 steps | 39 (48%) | 34 (41%) | 1,057 s | 248 s | 67 (34%) | 60 (30%) | 951 s | 224 s |
| If no merge had changed `mike-base` at all | 0 | 0 | 801 s | 186 s | 0 | 0 | 743 s | 174 s |

**The share of merges falls by more than a third, and the mean build by about a tenth.** The last
row is the reason: it is the most that any change to `mike-base` could reach, and it is still two
thirds of today's cost. Of the 59 merges that recompile everything, 20 also change production
code in `mike-launch` or `mike-runtime`, which recompiles nearly as much, and 20 more change
`mike-features` or `mike-knowledge`. Only 13 change none of the crates in between.

### The 13 steps

Each step would be one pull request that leaves `main` working. They are in the order of the
largest saving available at that point, so a saving depends on the steps before it. A reference is
one use of one name in one file, from code that stays below the code that moves.

| # | Step | Main files (under `crates/mike-base/src`) | Would go to | Lines | References to cut | Merges of 82 that change / recompile `mike-base` after it | Saved per merge, from scratch / incremental |
|---|---|---|---|---|---|---|---|
| 1 | Capture writer | `store/persistence/{request_write*, request_record*, request_snapshot*, request_admission, turn_lifecycle, agent_instance_capture}` | a new crate | 3,400 | 32 | 62 / 58 | 12 s / 2.6 s |
| 2 | Lessons and held blocks | `lesson_cache`, `lesson_shape`, `held_blocks` | `mike-lessons`, `mike-features` | 2,500 | 34 | 59 / 55 | 16 s / 3.7 s |
| 3 | Settings by owner | `settings/meta_*`, `settings/overlay_apply*`, `config/overrides*` | the crate that reads each | 6,700 | 16 | 58 / 54 | 9 s / 2.0 s |
| 4 | LLM clients | `llm/{openrouter, side_call, claude, codex, agy, limiter, budget, key}`, `anthropic_cli` | `mike-features` | 10,400 | 124 | 56 / 52 | 11 s / 2.4 s |
| 5 | Requests in progress | `store/{updater, request_stub, held_requests, placement_held, terminal_snapshot}`, `in_flight` | `mike-features`, the new crate | 3,300 | 16 | 55 / 51 | 5 s / 1.1 s |
| 6 | Placing sessions | `store/persistence/{project_state/*, session_tree, location_*}`, `workspace` | the new crate | 3,000 | 60 | 53 / 48 | 15 s / 3.3 s |
| 7 | Worker roles | `worker_roles`, `store/persistence/{worker_leases, scoped_work}`, `client_takes` | `mike-knowledge`, `mike-features` | 1,900 | 20 | 49 / 44 | 20 s / 4.5 s |
| 8 | Wire and extraction | `wire`, `extract`, `sse`, `conversation` | `mike-features` | 5,200 | 28 | 47 / 41 | 8 s / 1.8 s |
| 9 | Turn search | `store/persistence/{operator_turns, content_search}`, `analysis/embeddings` | `mike-knowledge` | 3,500 | 12 | 44 / 38 | 13 s / 2.8 s |
| 10 | Upkeep of stored rows | `store/persistence/{*_backfill, *_repair, sent_content, messages}` | the new crate | 6,600 | none new | 43 / 37 | 4 s / 0.8 s |
| 11 | Session state | `session_state`, `store/persistence/session_state` | the new crate | 700 | 20 | 42 / 36 | 9 s / 2.0 s |
| 12 | Machine state | `machine_state`, `mike_state`, `store/persistence/state` | `mike-features`, `mike-knowledge` | 3,100 | none new | 40 / 35 | 5 s / 1.0 s |
| 13 | What is left | `resolvers`, `agents`, `metrics`, `web_base` and other small modules | `mike-features`, `mike-knowledge` | 5,000 | none new | 39 / 34 | 3 s / 0.6 s |

### Step 1, measured

The same changed line in `request_write_orchestrator.rs`, in `mike-base` and then in the crate it
moved to. Both are the second edit in a checkout already built, one run each:

| | In `mike-base` | In its own crate |
|---|---|---|
| Crates recompiled | 9 | 3 |
| `cargo test --workspace --no-run` | 111 s | 58 s |
| Compiler runs added up | 312 s | 139 s |
| Tests of its own crate built, and one run | 36 s | 3.5 s |

The gain is real for whoever edits that code, and small over all merges: 15 of the last 82
changed it, but the number that recompile everything went down by one.

## What each crate costs

With incremental builds the expensive crate is `crates/mike`, not `mike-base`. The last 82
merges:

| Crate | Merges that change it | that rebuild it | One rebuild from scratch | One incremental rebuild | Mean per merge, incremental |
|---|---|---|---|---|---|
| `mike`, with `mike-mcp` | 51 | 81 | 517 s | 131 s | 129 s |
| `mike-features` | 44 | 70 | 258 s | 54 s | 46 s |
| `mike-base` | 64 | 64 | 155 s | 42 s | 33 s |
| `mike-fleet` | 15 | 63 | 157 s | 29 s | 22 s |
| `mike-lessons` | 34 | 75 | 106 s | 19 s | 18 s |
| `mike-launch` | 24 | 61 | 84 s | 20 s | 15 s |
| `mike-knowledge` | 19 | 65 | 49 s | 11 s | 9 s |
| `mike-runtime` | 3 | 59 | 21 s | 6 s | 4 s |

**No other crate has a cut that pays more.** A search looked in each one for files that could
leave it and sit beside the chain. The best sets found would save 2.5 s a merge in `mike-launch`,
2.3 s in `mike-features`, 1.3 s in `mike-knowledge`, 0.7 s in `mike-runtime`, and nothing in
`mike-fleet` and `mike-lessons`.

**The test programs of `crates/mike` do.** Half of the 121 s that `mike` itself takes goes into
the programs under `crates/mike/tests`. Each one that contains the `mike` library takes about 3 s
to link, however small it is. Moving the tests of five small ones (`cli`, `schema`,
`release_contracts`, `reminder_on_token`, `doctor_database_contracts`) into `integration` was
estimated to save about 15 s of compiler time in 81 of 82 merges, and was to be kept only if it
saved 10 s or more. Measured in #994 with four one-line edits before and four after, it saves 22 s
of compiler time, 103 s to 82 s. The wait falls by 9.6 s, 45.2 s to 35.6 s, as the programs were
linked side by side. The change was kept.

## What would have to change

Any of these would be a reason to measure again:

- **Merges change `mike-base` alone.** Today 13 of the 59 merges that recompile everything change
  none of the crates between `mike-base` and `mike`. If that were most of them, code moved out of
  `mike-base` would no longer be recompiled for another reason.
- **Most builds are from scratch again.** The 13 steps would then save 129 s a merge and not 29 s.
  The slow first builds described above point that way. Finding out why they did not use the saved
  work comes first, because it is worth minutes a build and moves no code.
- **Long work in one area.** Someone who edits the capture writer for weeks saves about 30 s on
  every edit and test from step 1 alone.
- **Something else needs the boundary.** The steps cost most where `mike-base` uses the code that
  would leave: 338 references in all, 98 of them a lower crate asking an LLM a question. If one of
  those boundaries is built for its own sake, the step behind it becomes cheap.

As a guide to size: the change to the test programs is kept only from 10 s a merge. No single step
here reaches half of that.

## How a split would be done

- **The database handle** stays in `mike-base`, as the pools and a few caches. Queries leave with
  their owner, through ADR 0002's repository accessor. A crate keeps its cache in
  `persist.memo::<T>()`. Where `mike-base` calls something that left, it declares a trait with
  exactly the calls it makes, as `NewSessionHook` does today.
- **Types that both the wire format and SQL use** stay when two crates that cannot see each other
  name them, as with `InterceptedRequest`. The functions around them can leave.
- **sqlx's offline data** does not change. Each file in `.sqlx/` is named by a hash of the query
  text, and step 1 changed none of them.
- **Test fixtures.** `TestDb` and the seed helpers stay behind `test-seams`. A test moves with the
  code it tests, and one that needs a feature as well goes to `crates/mike/src/cross_crate_tests`.
  A fixture shared with another crate's tests recompiles every crate when it changes: step 1 was
  planned at 57 merges that recompile everything and came out at 58 for that reason.
- **Feature toggles** stay whole. 1 of the last 82 merges changed them.

## Other ways that were compared

| Alternative | Why not |
|---|---|
| Move to `mike-launch` or `mike-runtime` whatever they can hold | It takes the share down to 35 of 82 on paper, with the same mean build. Every other crate depends on those two as well. |
| Move only code that nothing below uses, with no traits | 63,000 lines could move, but the mean build falls only from 88% to 86% of a full rebuild: 40,000 of the lines land in `mike-runtime` and `mike-launch`. |
| Split `mike-base` by layer (types, database, LLM) | The layers would sit on each other, and the busy modules are in all three. |
| A crate for the LLM clients, another for the wire format | `mike-features` is already the lowest crate that needs them. |
| Wait for Cargo to skip crates whose interface did not change | Stable Cargo 1.100 has no such option. |

## How the numbers were made

- **Merges** are the first-parent commits of `main` that changed a `.rs` file, counted back from
  `5aa2d7dc`. A file that was renamed later counts at its later place. A changed test counts as a
  change to `mike-base`, but not as one that recompiles the crates above.
- **References** come from rust-analyzer's index of the whole workspace, so a name reached through
  a re-export counts where it is defined.
- **Build seconds** per merge are estimates from lines. Each crate has two rates per 1,000 lines,
  one from scratch and one for the second one-line edit, each from one run of `cargo --timings` on
  4 CPUs. They are good for comparing layouts, not for predicting one build. The incremental rate
  is the best case for a merge.
- **Later merges move them.** With #844, which took setup out of `crates/mike`, the estimated
  seconds are 3 to 5% lower. The counts are the same.
