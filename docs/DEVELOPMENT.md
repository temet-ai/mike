---
title: Development
status: active
created: 2026-07-08
updated: 2026-12-31
summary: Scripts that exist, what the nightly job runs, and house rules for code in mike.
---

# Development

For the stack itself see [`GETTING_STARTED.md`](GETTING_STARTED.md).

## Scripts that exist

| Script | What it is |
|---|---|
| `scripts/cx` | cargo with `.env` and the checkout's `CARGO_TARGET_DIR` preloaded; sends `check`, `clippy`, `test`, `nextest` and `build` through mbx when it is installed |
| `scripts/sb-test` | the frontend test runner: svelte-check, unit, integration and Storybook browser tests |
| `scripts/lint-rust` | Clippy thresholds, suppression, architecture and log-field checks, the 500-line file cap |
| `scripts/sqlx-prepare` | regenerates `.sqlx/` |
| `scripts/nightly-tests` | the nightly job |
| `scripts/deploy-proxy.sh`, `scripts/start-proxy.sh`, `scripts/deploy-infra` | deploys |
| `scripts/cargo-sweep-all`, the `mike-dev-cargo-sweep` timer (`scripts/install-dev-timers` on deus and infra), `scripts/install-cargo-sweep` on the Mac | every six hours on each machine: `scripts/leftover-sweep` removes worktrees and scratchpad folders that sessions left idle for 3 days with nothing uncommitted, then idle build folders are emptied. A build folder under 10 GB that is in use keeps all its builds, and one with a file `.sweep-keep` in it, or beside it, is never touched. On the Mac it runs from a copy that the installer makes of the files in `scripts/lib/cargo-sweep-files`; a deploy there renews the copy when it differs from the deployed commit, and says so when it could not |
| `scripts/disk-report [--detail]` | free disk, the last sweep, whether the sweep installed on the Mac is the checkout's, and what sessions have left since, on omit, the Mac, infra and deus; the morning report runs it |
| `scripts/check-test-tiers` | static classification of test sources; `.config/test-tiers.json` is the reviewed partition and `.config/nextest.toml` uses the same filters |

Storybook, the interactive workbench at `:6006`, is the systemd user unit `mike-stack-storybook`.

## Builds and the shared cache

`scripts/cx` builds through mbx into `target/mbx-1`, the same directory for every session in a
checkout, so a new session goes on from the compiler's saved work of the last one. A second build in the
same checkout waits until the first has compiled (`cx: waits for the build in …`), and when both want the same
build it then finds everything built. It waits longest for a build from scratch. It gives its place at the build
gate back while it waits, so a build in another checkout can run, and asks for one again afterwards. `ps` shows what
it waits for: `flock <checkout>/target/mbx-1/debug/.cargo-lock true`. On the Mac, whose gate has one place, it waits
at the gate. Without `flock` and without a gate, cargo waits (`Blocking waiting for file lock on build directory`).

**An edit while another session's tests run reaches those tests.** A waiting build starts when the first has
compiled, not when its tests are done. If a file was edited in between, it replaces the test programs in
`target/mbx-1`, and the tests that the first session has yet to start run the edited code. Run them again before
you believe a failure in code that another session is editing.

The first build in a checkout, and the first after main was taken in, puts what it compiles into the
shared store, and another checkout at the same commit restores it instead of compiling. In every
other build, a crate you edited stays in this checkout, and the rest comes from the store. With mbx 2.5.1
a checkout keeps the compiler's saved work of every crate it compiled itself with that version, and uses it also for the first build
after a merge and the first edit after that. With a version before 2.1.0 those two compile whole crates: 647 s for
that edit, against 83.

On omit no session has to be that first one after a deploy between 22:00 and 06:00: `scripts/warm-checkouts`
then compiles the deployed commit's tests and lint in a worktree of its own, `.claude/worktrees/warm`. The
next deploy stops it if it is still running. By day it does not run, because the checkouts share a disk with
the capture database and mike's statements time out behind a quarter of an hour of compiling.

Testing one crate after another takes the same builds of what they share. cargo decides two things
about a dependency by what is built together in one command, and either one, when it differs, compiles
the dependency and every crate above it again:

- Its features. `scripts/cx` names `crates/mike-unify` beside the crate you name, for check, clippy,
  test and nextest. That crate has no code, and its dev-dependencies ask for what the tests of the
  whole workspace ask for.
- The debug information of a library that macros use, such as `proc-macro2`: it gets some only when a
  test uses the same library. So each crate has the few that this is about as dev-dependencies, marked
  `not used`.

No program that ships contains anything because of this, and `cx build` and plain cargo do not name
`mike-unify`. `scripts/lint-rust-one-build`, part of `scripts/lint-rust`, compares cargo's plan for
each crate's tests with the one for the whole workspace. When a changed dependency makes them differ,
it says which, and `scripts/lint-rust-one-build --fix` writes both lists again. `cx check -p <crate>`
without its tests still takes the crate's own features, so it shows whether the crate compiles alone.

The saved work of all checkouts together is kept under 20 GiB (40 on omit) and for 30 days
(`MBX_GC_INCREMENTAL_MAX_SIZE`, `MBX_GC_INCREMENTAL_MAX_AGE`). A checkout that built every test holds about
10 GB of it. When the disk has less free than `MBX_GC_MIN_FREE_SIZE`, mbx removes saved work first, however
new it is. The six-hourly sweep (`scripts/cargo-sweep-all`) removes the saved work of a checkout that no
longer exists.

**What is still compiled whole or again**, whichever version is installed:

- The first edit in a checkout that has only restored the crates, such as a new one: there is no saved work to
  start from. With mbx 2.5.1 that edit took 512 s, and the next one 89.
- In a second checkout, a crate that gained or lost a source file in the merge, although the first checkout
  stored it: mbx looks it up by the file list of the build before. A new checkout restores it.
- After a merge that changes types all over `mike-base`, nearly everything: rustc finds the saved work and
  redoes it, with plain Cargo too.

**mbx counts a crate as built from saved work also when the compiler ignored that work.** Do not go by
its count (`private_state_existing_compilations`). Look at the seconds the crate takes, against those of its
first build (`scripts/cx check -p <crate> --timings`), or ask rustc: point `RUSTC` at a script with the
lines below, build, make an edit and build again. The second build must not print `completely ignoring
cache`. The first always does, because the script itself changes the arguments.

```sh
#!/usr/bin/env bash
case " $* " in *incremental=*) export RUSTC_BOOTSTRAP=1; set -- "$@" -Zincremental-info ;; esac
exec "$(rustup which rustc)" "$@"
```

`scripts/cx` leans on where mbx keeps its notes, which mbx does not promise. Before the machines get another
mbx, run `MBX_BIN=<new mbx> scripts/test-cx-saved-work`. What a machine has to do for 2.5.1, and how to go
back, is in [the trial's README](../scripts/mbx-trial/README.md#23-december-2026-mbx-251).

Another build profile for our own machines was measured on 22 December 2026 and not adopted: none
brought a one-line change under a third of its compile time without slowing requests by more than
10%. LTO, codegen units, `opt-level` and mold are all in
[the table](../scripts/mbx-trial/README.md#22-december-2026-no-build-profile-is-fast-enough).

## What runs when

- There are no git hooks.
- Clippy and every test tier run nightly (`scripts/nightly-tests`, the `mike-dev-nightly-tests` systemd user timer, enabled where `.env` sets `MIKE_DEV_NIGHTLY_TESTS=1`). [`GITHUB_WORKFLOWS.md`](GITHUB_WORKFLOWS.md#rust-qualityyml) lists the rest. Before a commit, test and lint the crates you changed: `scripts/cx nextest run -p <crate>`, `scripts/lint-rust -p <crate>`.

## Test runtime

The budget is **15 seconds per crate**, measured by summing JUnit testcase durations
across every test tier. Compilation and build-gate waits are separate. Elapsed parallel
execution is useful to report, but adding threads or shards does not reduce this budget's
measure. Existing over-budget crates must reduce the affected cost and report what remains;
new work must not add runtime debt. CI runs the suites; the cumulative budget currently
requires PR evidence and is not an automatic per-crate CI gate.

For each changed crate, retain a before run and an after run with the same machine, profile
and concurrency. Reuse an existing matching baseline when available. With
`MIKE_TEST_ADMIN_URL` set to the disposable test database, run:

```sh
SQLX_OFFLINE=true scripts/cx nextest run -p <crate> --profile timing --test-threads 8 --no-fail-fast --retries 0
```

The `timing` profile includes all tiers and writes JUnit to
`<target-dir>/nextest/timing/junit.xml`; `CX_PRINT_TARGET_DIR=1 scripts/cx nextest run`
prints the target directory. Save the XML before another run overwrites it. Sum each
`testcase` element's `time` by crate, including every test binary. Record source commits,
test counts, failures, cumulative time and execution wall time in the PR. Explain any
inventory difference; do not compare omitted or skipped tests as a speed improvement.
Use `scripts/lint-rust -p <crate>` for lint and keep completed checks unless subsequent
changes affect their coverage.

The [Rust test rules](../.claude/rules/rust-database-reliability.md#tests) cover fixture
reuse, pure versus integration coverage, controlled clocks and waiting for complete state.
A test that needs a fake program links a committed one into its own folder instead of writing it:
macOS checks each new program on its first run, which took 0.14 s on an idle machine and 0.4 to
0.8 s on a busy one, against 4 ms for a link to a program it knows. `test_programs::link` in
`mike-launch` does this for `herdr`, `tmux` and the terminal programs.
Examples are `proxy-forward/src/health_tests.rs` for timer boundaries,
`mike-features/src/judge_worker/ownership_tests.rs` for virtual time around real I/O,
and `mike-base/src/store/placement_held_tests.rs` for waiting for both committed rows
and in-memory release. All three paths are under `crates/`.

## Builds share one machine-wide limit

Every heavy cargo build on a machine (check, clippy, build, test, nextest, bench, install) goes through temet-work's build gate: `scripts/cx`, the deploy scripts, nightly, and plain cargo, which the gate's `~/.local/bin/cargo` wrapper sends through it. The gate lives in temet-work ([`scripts/build-gate/`](https://github.com/temet-ai/temet-work/tree/main/scripts/build-gate), whose README says how it works); install or update it on a machine with `scripts/build-gate/install` from a temet-work checkout. This repository's scripts reach it through `scripts/lib/heavy-build.sh`, which sources the installed gate, or, where none is installed, runs builds at nice 19 (deploy builds at nice 10) on half the processors.

- **Work builds** (sessions, nightly, make) take one of the machine's slots: two on omit and one on the Mac. A work build waits while every slot is taken, and it names the builds it waits for.
- **Deploy builds** (`start-proxy.sh`, `deploy-proxy.sh`, release builds: `heavy_build_run deploy`, or `BUILD_GATE_CLASS=deploy`) have a slot of their own and never wait for work builds.
- **On Linux**, the gate keeps available memory above its floor (2403 MB on omit, where the sessions alone leave about 3 GB) by throttling work builds, never a deploy build. `BUILD_GATE=off` runs one build without the gate.

## Test databases

Database-backed tests need an explicit `MIKE_TEST_ADMIN_URL` pointing at a disposable PostgreSQL instance with pgvector. `scripts/test-db/up.sh` starts one on every machine and in CI, with its data in memory and no password check: cloning a database for a test takes 70 ms there, and a password login cost a debug build about 50 ms on each of a test's connections. Stopping it empties it. The fixture refuses the known live-capture instance and creates only its disposable databases.

**Sessions share one server, eight tests at a time.** A test process takes one of eight places on the server before it makes its database and keeps it until it ends (`test_support/places.rs`, advisory locks on the admin connection). The others wait in the order they came, so the server carries the load of one suite whatever number of sessions run theirs, and none of a test's database time limits run while it waits. Without this, eight sessions of eight tests filled the server's 2 GB, because a test database takes 37 MB, and tests failed in every session. Making and dropping databases also gets slower the more of them there are at a time. A place belongs to a process, so this holds for nextest, which gives each test its own; `cargo test` runs all its threads on one place. The places are counted in the database that `MIKE_TEST_ADMIN_URL` names, so sessions share them only when they name the same one. After ten minutes without a free place the test fails and names the processes that hold them (`mike-test-<pid>`).

**A run's databases go when its run is over.** Each test process marks its run as alive with an advisory lock, and each test's own database carries its run in its name. The next run that makes a shared database first drops every database of a run that has no process left, so what a killed run leaves does not add up. The server also ends the login of a killed test that was still waiting for a place (`client_connection_check_interval`).

**Test databases wait longer than production.** The URL of a test database gives 60 s for a lock and 120 s for a statement, which replace the pools' 5 s and 5 to 30 s ([`CONFIGURATION.md`](CONFIGURATION.md#storage)). It says so as `options=-c%20lock_timeout%3D60s…`, because `psql` refuses the `options[lock_timeout]=60s` form. A test that checks production's limits connects through `TestDbHandle::url_with_production_limits`.

Test builds hold no migrations. A test that needs them reads the `.sql` files of its own checkout at run time (`store/persistence/migrations_source.rs`), so adding or changing a migration recompiles nothing. Release builds embed them in the binary, and a deploy refuses a binary whose set differs from its source (`scripts/lib/migration-guard.sh`).

`TestDb` prepares a template named after the names, sizes and modification times of those files, so only the first test after a change runs the migrations. Handles cloned from that current template open their pools without running migrations again. Historical fixtures from `acquire_at_version` still migrate when `persist()` is called; migration tests can also call the production connection methods directly.

On Linux, Docker Desktop excepted, `up.sh` runs the container on the machine's own network, bound to 127.0.0.1: the port proxy took a tenth of the CPU of a run.

**Test executables are linked at a fixed address** on GitHub's Linux runners only (`crates/test_executable.rs`, called by the shared build script `crates/query_files.rs` for every crate without a `src/main.rs`). Every test is a process of its own, and a position-independent debug executable spends half of its start on 142,000 relocations. Shipped binaries are not affected. mbx keeps no saved work for a compile with a linker argument, so at a desk it made each edit of `mike-features` take 56 s instead of 33.

The schema checksum test compares the migrations to `crates/mike/tests/schema/migration-baseline.json`, frozen at source `3cadea314`. Existing migration versions keep their checksum.

### Migration numbers

A migration's number is the digits before the first `_` of its file name. No two migrations may share one, because sqlx refuses to apply either. A new one must be higher than every number on main, because `mike serve` refuses a migration older than one already applied. Either mistake stops the deploy on every machine.

`scripts/check-migration-order [MAIN] [COMMIT]` checks both (default: `origin/main` and `HEAD`). GitHub runs it on each pull request with Rust or SQL changes, and on main after each merge. `scripts/merge-check` runs it against main as it is at that moment. Two pull requests can each pass alone and still bring the same number, as #1071 and #1074 did on 26 December 2026. So when you merge a pull request with a migration by hand, run this just before:

```sh
git fetch origin && scripts/check-migration-order
```

When it fails:

| It says | Do this |
|---|---|
| `two migrations have the version N` | If main has already renamed one of the two, merge main into your branch. Otherwise rename your own migration to a number above every other |
| `N sorts below M, the newest migration on main` | Rename your migration to a number above M |

Change the number wherever your change uses it: tests that read the file with `include_str!`, `docs/SCHEMA.md` and `docs/ARCHITECTURE.md`. If main itself holds two migrations with one number, stop the deploys, ask the database which of them is applied (`SELECT version, description FROM _sqlx_migrations ORDER BY version DESC LIMIT 5`), and rename one that is not, in a small pull request of its own. Never rename a migration that is applied anywhere.

### Tests and the mike on this machine

A test never asks the mike that runs on the machine, because its answer changes with that mike's settings and model. In test builds the HTTP clients refuse mike's default inspect address, `127.0.0.1:9989`, and the test fails with "a test asked http://127.0.0.1:9989/…, the default inspect address". Give the code under test the address of a stub. Where nothing should answer, `ProxyConfig::for_tests_without_a_mike()` names an address that nobody listens on. The refusal is in `mike-base/src/http_client.rs`, and `mike-mcp` and `proxy-forward` have their own. A test that calls `reqwest` directly is not covered.

A test that compares a time from the database with one from the machine must take both from the database (`SELECT clock_timestamp()`), because the two clocks can differ by a fraction of a second (#1072).

## House rules

- **Avoid `#[allow(...)]`** to silence clippy or dead-code warnings; fix the code instead.
  Test-helper modules under `crates/mike/tests/common/` carry `#![allow(dead_code)]` where a
  symbol is only used by some of the binaries that share the module. Complexity-policy
  suppressions are never allowed: cognitive complexity, argument count and function length are
  denied and a source scanner rejects attributes that could lower them. Rust files are capped at
  500 lines with no legacy allowlist.
- **No `.unwrap()` / `.expect()`** on `std::Option`/`std::Result`, enforced workspace-wide via
  `-D clippy::unwrap_used -D clippy::expect_used` in `.cargo/config.toml`'s
  `[target.'cfg(all())']` rustflags. Use `?` with `anyhow::Result`. The lint matches only the std
  methods; a differently-named `.unwrap()` (e.g. `chrono::LocalResult::unwrap()`) is not caught.
- **The design system is binding.** [Storybook's Foundations stories](http://localhost:6006/?path=/story/foundations-style-guide--core) (FUNK)
  govern every visual decision; [`frontend/CONVENTIONS.md`](frontend/CONVENTIONS.md)
  governs component code. No raw hex, no inline px, no hand-rolled dialogs.
- See [`../AGENTS.md`](../AGENTS.md) for agent routing and code search, and
  [`../.claude/rules/inspection-fidelity.md`](../.claude/rules/inspection-fidelity.md) for the
  inspection-fidelity rule.

## Links

- [`../README.md`](../README.md): project overview
- [`../AGENTS.md`](../AGENTS.md): project rules for coding-agent sessions
- [`GETTING_STARTED.md`](GETTING_STARTED.md): first-run setup
- [Mike Roadmap](https://github.com/orgs/temet-ai/projects/1)
