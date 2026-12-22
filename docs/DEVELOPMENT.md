---
title: Development
status: active
created: 2026-07-08
updated: 2026-12-22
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
| `scripts/cargo-sweep-all`, the `mike-dev-cargo-sweep` timer (`scripts/install-dev-timers` on deus and infra), `scripts/install-cargo-sweep` on the Mac | every six hours on each machine: `scripts/leftover-sweep` removes worktrees and scratchpad folders that sessions left idle for 3 days with nothing uncommitted, then idle build folders are emptied |
| `scripts/disk-report [--detail]` | free disk, the last sweep and what sessions have left since, on omit, the Mac, infra and deus; the morning report runs it |
| `scripts/check-test-tiers` | static classification of test sources; `.config/test-tiers.json` is the reviewed partition and `.config/nextest.toml` uses the same filters |

Storybook, the interactive workbench at `:6006`, is the systemd user unit `mike-stack-storybook`.

## Builds and the shared cache

`scripts/cx` builds through mbx (2.5.1) into `target/mbx-1`, whatever the session. mbx keeps two things:

- **The shared store.** The first build in a build directory, and the first build after you take main
  in, go to the store. Another checkout of the same commit restores them instead of compiling.
- **The saved work of each checkout.** mbx keeps the compiler's incremental state for each workspace
  crate that the checkout compiled, and compiles a changed crate from it, also in a new session.

A build of your own edits stays in your checkout and is not stored.

**The build directory must keep its path.** mbx passes it to rustc for every crate with a build script,
and rustc drops all of a crate's saved work when an argument differs. For the same reason a crate must
not read a generated file from `OUT_DIR` when it can read a `cargo::rustc-env` value.

**Two builds at the same time in one checkout.** A build that finds another one running takes
`target/mbx-2`. It does not wait and does not touch the saved work, so it compiles the changed crates from
scratch. Builds that wait for each other at the build gate share `target/mbx-1`. Each build removes the
`target/mbx-*` directories that nothing was built in for six hours, those of old sessions
(`target/mbx-<session>`) too.

**What is still compiled from scratch, or nearly:**

- A crate that this checkout restored and has never compiled, at its first change.
- Most of the workspace after a merge that adds or changes types in a low crate such as `mike-base`, as most
  merges do. rustc finds the saved work but has to redo almost all of it, with plain Cargo too: `mike-launch`
  takes 36 s after #841 and 40 s from nothing. So the build of every test after taking in #841 takes 889 s
  against 1,071 s from scratch, and no cache setting gets it under half. A one-word edit in a new session takes 101 s.
- Everything with an mbx older than 2.1.0.

**Is the saved work used? Do not go by mbx's count.** `private_state_existing_compilations` in its report,
which it describes as compilations started from saved work, says only that there was some. It counts a
crate also when rustc then ignored the work and compiled everything. Look at one of these instead:

- The seconds the crate takes (`scripts/cx check -p <crate> --timings`) against those of its first build.
- rustc's own word. Point `RUSTC` at a script with the lines below, build, make an edit and build again. The
  second build must not print `completely ignoring cache`. The first always does, because the script itself
  changes the arguments.

  ```sh
  #!/usr/bin/env bash
  case " $* " in *incremental=*) export RUSTC_BOOTSTRAP=1; set -- "$@" -Zincremental-info ;; esac
  exec "$(rustup which rustc)" "$@"
  ```

`scripts/test-cx-saved-work` asks rustc this way. Run it with a new mbx before the machines get it.

mbx removes saved work in two cases:

- **The disk is short.** With less free than `MBX_GC_MIN_FREE_SIZE` mbx removes the saved work
  **first**, however new it is, and then the store. Every build then starts from scratch, so look at the
  free disk when builds are slow again. The limit is 20 GiB on the Mac, 60 GiB on
  omit and mbx's own elsewhere (10% of the disk, from 5 to 50 GiB). `$MBX_CACHE_DIR/actions/gc/v1/last-sweep-report`
  says what was removed and why.
- **The saved work of all checkouts together is over 20 GiB** (`MBX_GC_INCREMENTAL_MAX_SIZE`). The least
  recently used goes first. A build of every crate's tests keeps about 10 GB, so that is two such checkouts.

[`scripts/mbx-trial/README.md`](../scripts/mbx-trial/README.md#22-december-2026-the-first-build-after-a-break)
has the measurements.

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

Test builds hold no migrations. A test that needs them reads the `.sql` files of its own checkout at run time (`store/persistence/migrations_source.rs`), so adding or changing a migration recompiles nothing. Release builds embed them in the binary, and a deploy refuses a binary whose set differs from its source (`scripts/lib/migration-guard.sh`).

`TestDb` prepares a template named after the names, sizes and modification times of those files, so only the first test after a change runs the migrations. Handles cloned from that current template open their pools without running migrations again. Historical fixtures from `acquire_at_version` still migrate when `persist()` is called; migration tests can also call the production connection methods directly.

On Linux, Docker Desktop excepted, `up.sh` runs the container on the machine's own network, bound to 127.0.0.1: the port proxy took a tenth of the CPU of a run.

**Test executables are linked at a fixed address** on Linux (`crates/test_executable.rs`, called by the shared build script `crates/query_files.rs` for every crate without a `src/main.rs`). Every test is a process of its own, and a position-independent debug executable spends half of its start on 142,000 relocations. Shipped binaries are not affected.

The schema checksum test compares the migrations to `crates/mike/tests/schema/migration-baseline.json`, frozen at source `3cadea314`. Existing migration versions keep their checksum.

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
