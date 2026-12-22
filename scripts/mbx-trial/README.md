# Building through mbx

`mbx` (github.com/jdx/mr-boxington, 2.5.1) is a build cache for Rust. It
restores compiler outputs that an earlier build, in any checkout or build
directory on this machine, already produced, and it gives the builds that run
through it one shared processor and memory budget. A trial on 5 October 2026
restored the binary of crate `mike` at a second checkout path in 5 s against 130 s
cold.

What it is for here: seats of a fleet share one `target/` and queue behind
cargo's lock. With mbx, a seat can build into its own directory in the same
checkout and have identical units restored, so it does not queue.

## The default, and the opt-in

`scripts/cx` sends `check`, `clippy`, `test`, `nextest` and `build` through mbx
whenever mbx is installed and no other build directory is named, into
`target/mbx-1` (`select_build_cache` in `scripts/lib/preflight-toolchain.sh`),
so a new worktree restores from the store instead of building cold. `nextest` runs as
`cargo-nextest` with `CARGO` set to mbx, so the `cargo test --no-run` it issues to build
the test binaries goes through the store and nextest only runs them. `build` with
`MIKE_BUILD_IDENTITY=git` (`make install`, the release scripts) stays on plain cargo,
which embeds the commit through build.rs; the deploy build stamps it instead (below).
Every uncached subcommand stays on plain cargo, because mbx runs what it does not cache
as plain cargo inside its own directory. Heavy builds take a turn through the machine-wide build gate
and run at low priority on half the processors (temet-work's build gate, through `scripts/lib/heavy-build.sh`). Plain cargo is refused
in an `mbx-*` directory, and `MIKE_BUILD_CACHE=cargo` forces plain cargo. What
follows describes the explicit form, `MIKE_BUILD_CACHE=mbx` with a named directory,
which the default uses under the hood.

```
MIKE_BUILD_CACHE=mbx CARGO_TARGET_DIR=target/mbx-a scripts/cx check -p mike --lib --tests
```

With `MIKE_BUILD_CACHE=mbx`:

- the cargo subcommand runs through mbx (`MBX_BIN`, else `mbx` on `PATH`, else
  `/mnt/data/mbx-trial/bin/mbx`; a clear error when none exists);
- `CARGO_TARGET_DIR` must name the build directory. `target` and
  `target/fleet-check` are refused, because plain cargo builds there;
- mbx's store is `MBX_CACHE_DIR`, default `~/.cache/mike-mbx` when that is on the
  checkout's filesystem, else `.mbx-store` in the main checkout (`cx_mbx_store_dir`).
  mbx restores by hard link or clone only within one filesystem; across two it copies
  every byte, so each build directory became a full copy of its build;
- every session builds in `target/mbx-1`, and a build that runs beside another one in the
  same checkout in the next number (`cx_mbx_slot`). Each build removes the `mbx-*`
  directories beside its own in which nothing changed for six hours
  (`CX_MBX_SLOT_MAX_AGE_MIN`, default 360; `mbx-deploy*` stay);
- sccache and `RUSTC_WRAPPER` are off, and the lld `--config` arguments cx adds
  for plain cargo are not passed;
- `MBX_TARGET_VIEWS=0` and `MBX_TARGET_SEED=0` are set, so mbx never moves,
  links or collects a real `target/`;
- mbx's automatic collection stays on (`gc.auto`): a build trims the store to
  `gc.max_size` once an hour, and further when the disk has less free than
  `gc.min_free_size`. With it off the store reached 567 GB and filled `/` on
  16 November 2026;
- `MBX_SHARE_WORKSPACE_ROOT=1` is set, so a workspace crate compiles to the same
  bytes in every checkout (see "14 November 2026" below);
- mbx saves the compiler's work on each workspace crate from the first build on, and the
  build after taking main in starts from it and is still stored for other checkouts
  (`cx_mbx_share_main`; see "22 December 2026" below). `scripts/test-cx-saved-work` checks
  both with the installed mbx.

- `crates/mike/build.rs` gives the build a fixed identity (sha, short sha and
  time `mbx-build`, dirty `false`) instead of the commit and the clock. Without
  it the compile key of crate `mike` changed on every build and mbx reported
  "compiler environment input changed: MIKE_BUILD_SHA". A build without the
  opt-in reports the real commit as before.

## Diagnose disk pressure before cleaning

Distinguish the shared **mbx store** (`MBX_CACHE_DIR`, normally
`~/.cache/mike-mbx`) from a checkout's **build directory** (`CARGO_TARGET_DIR`,
such as `target/mbx-1`). They have different owners and cleanup paths.
The `scripts/cargo-sweep-all` target sweep is not a substitute for mbx store
collection. Its default discovery scope spans other projects too; inspect its
`--dry-run` output before considering a sweep. Do not run plain Cargo in an
mbx build directory or use `cargo clean` as a cache-repair shortcut.

Start with read-only checks on the affected machine: identify the full filesystem,
the configured store and target paths, their sizes, and any active builds. Check
the actual checkout's `prepare_mbx_build_cache` implementation and installed mbx
version/configuration rather than assuming a setting described in a PR is live.
Do not delete a shared cache or an active build directory based only on its size.

[PR #332](https://github.com/temet-ai/mike/pull/332) merged as `4bf85f78`.
Source at `dd8e8e8c` unsets `MBX_GC_AUTO`, replacing the earlier forced-off
override so mbx's own collection configuration can apply,
while keeping target views and seeding disabled. Its reported disk-full incident
is not proof of recovery, and neither the merge nor this guide demonstrates
that collection ran or reclaimed enough space. Check the installed source,
installed mbx settings and post-collection free space separately. Store collection
does not by itself reclaim checkout target directories.

The same PR adds a Linux user-systemd background scope for heavy builds.
That is resource scheduling, not disk cleanup, and its effect depends on the
machine's actual slice configuration. It is not a shipped guarantee that builds
cannot interfere with desktop work.

## Deploy builds

`scripts/deploy-proxy.sh` checks out the HEAD it started from in `.claude/worktrees/deploy`
and builds mike there through mbx into `target/mbx-deploy`, as a deploy build of the build gate
(temet-work's gate through `scripts/lib/heavy-build.sh`: its own slot, `build-deploy.slice`, nice 10).
It skips the build when the live binary was deployed from HEAD and reports it (`.deploy/mike.deployed.commit` and `.deploy/mike.deployed.profile`).
The identity problem is solved outside the cached units: `crates/mike-base`
(`change_log/build.rs`) holds a 256-byte slot that opens with
`MIKE-BUILD-STAMP-SLOT-V1:`, and `current_build()` reads it with a volatile read.
Every crate compiles with the fixed `mbx-build` identity, so a commit changes no
compile key; after the build, the deploy copies the binary to `.deploy/mike.staged`
(a new file, never a hard link into the store) and
`scripts/lib/stamp_build_identity.py` writes `sha`, short sha, dirty and `built_at`
into the slot (re-signing ad hoc on macOS). `/api/health`'s `build` and `--build-info`
both read the slot; an unstamped slot falls back to the compiled identity. The deploy
refuses a staged binary whose `--build-info` is not HEAD. `--build-only` builds, stamps
and checks without a cutover; `MIKE_DEPLOY_BUILD_CACHE=cargo` returns to plain cargo.

`scripts/test-cx-build-cache` checks this without building anything.

## 23 November 2026: a deploy shipped a binary without its newest migration

Commit f39a107ea added one migration file. The deploy restored crate `mike` from the store
(`1 hits, 1 misses`), the binary reported the right commit, and it embedded the migrations of the
commit before. `sqlx::migrate!` reads the folder itself; on stable Rust it cannot tell rustc it
did, so rustc's dep-info lists only the files it `include_str!`s, and a new file changes no
input mbx keys the crate on. Plain cargo was not affected: `rerun-if-changed` on the folder
reruns the build script, and cargo then recompiles the crate. `crates/mike/build.rs` now hashes every file in the folder, by
name and bytes (`crates/mike/src/migrations_digest.rs`), and passes it to the compile as
`MIKE_MIGRATIONS_DIGEST`; `crates/mike/src/embedded_migrations.rs`, which holds the
`migrate!`, reads it with `env!`, so the digest is an input of the crate's key.
`crates/mike-base/build.rs` does the same for the `migrate!` that the tests use, so a database test never
runs without the newest migration.

`mike --list-embedded-migrations` prints the digest and the embedded versions, and
`scripts/lib/migration-guard.sh` compares them with the source's files. `deploy-proxy.sh`
refuses a staged binary that differs and rebuilds when the live binary reports HEAD but not
HEAD's migrations; `deploy-archive-build.sh` and `deploy-release-build` refuse such a build
before anything is installed. `scripts/test-migration-guard` checks the guard.

## Infra deploy builds

infra (aarch64) never builds Rust. deus installs GitHub's build of a commit
([`docs/RELEASING.md`](../../docs/RELEASING.md#githubs-arm64-build-for-a-deploy)), and builds the
ARM64 deploy itself when there is none, as described here. `scripts/deploy-infra
[--sha <commit>]`, run on omit, queues the commit on deus and returns; deus runs
`scripts/deploy-arm-local`, which builds natively (with its own mbx, cargo-zigbuild and
zig, on all four processors), installs the build on deus, copies the archives to
`infra:~/mike-deploy/<short>/` and runs `scripts/deploy-release-build --local` there. It
builds with `scripts/build-local-release aarch64-unknown-linux-gnu --deploy`, which differs
from a release build in three ways, and only for a deploy:

- profile `infra` (release without cross-crate LTO, 64 codegen units) instead of `dist`
  (thin LTO);
- through mbx into `target/mbx-deploy-<target>` of the `deploy-<target>` worktree, via
  cargo-zigbuild with `CARGO` set to the cargo shim (`mbx_cargo_shim`), on half the
  processors, where a release runs one job on plain cargo;
- `SOURCE_DATE_EPOCH` is kept out of the compile, because `build_identity.rs` reruns on
  it. mike compiles with the fixed `mbx-build` identity and is stamped with the commit;
  mike-mcp has no stamp slot and no workspace dependency, so it compiles with the commit's
  identity, and only that crate recompiles per commit.

The archives have the release shape (manifest `build.profile` is `infra`, `build_cache`
`mbx`), so infra's installer verifies and installs them unchanged
(`scripts/lib/deploy-archive-build.sh`, `prepare.py --deploy-build`). Release builds keep
`dist`, one job and plain cargo.

Measured on omit on 15 November 2026, aarch64, the whole `build-local-release` run (SPA,
compile, packaging, qemu smoke), with other sessions idle:

| Path | Cold | After a one-file change (`mike-features`) |
| --- | --- | --- |
| release (`dist`, one job, plain cargo) | 2197 s | 1919 s |
| deploy (`infra`, mbx) | 813 s | 504 s |

The release path rebuilds every workspace crate on any commit: it compiles the commit's
identity into `mike-base` and sets `SOURCE_DATE_EPOCH`, which every workspace build script
reruns on. The deploy path restores every dependency and every workspace crate below the
edited one. The 504 s, from the build directory's timestamps: about 1 min for the fetch,
the SPA and the restores, `mike_features` 2m 10s, `mike_lessons` beside it, the `mike`
library 4 min, its link 1.5 min and `mike_mcp` 25 s. A change only in crate `mike` skips
the first two. What is left is the crates above the change, which no cache can skip; a lower
`opt-level` shortens them (measured on 22 December 2026, at the end of this file).

## Three traps

1. **A build directory used through mbx holds read-only hard links** into the
   store. Plain cargo must never build in it: it would write through them.
   Use plain cargo only in `target/` and `target/fleet-check`; use the opt-in
   only in other directories.
2. **Never together with sccache.** mbx and sccache both want to be the compiler
   wrapper. The opt-in turns sccache off; do not set it back.
3. **Never let mbx move `target/`.** Its automatic target management would
   relocate the directory other seats build in. The three `MBX_*` variables above
   prevent it; do not unset them.

## The scripts

- `one-build.sh` builds `check -p mike --lib --tests` into `target/mbx-a`, then
  into `target/mbx-b`, one after the other, niced, with six build jobs. It
  prints seconds, units restored and the lowest available memory for each, and
  stops when available memory falls under 5 GB.
- `two-at-once.sh` starts the same two builds together and records both times and
  the lowest available memory; it stops when a `STOP` file appears in its output
  folder or memory falls under 5 GB.

## 6 October 2026: why the first build did not store crate `mike`

**Cause.** mbx's default `learned_incremental = true` (docs/incremental.md in
jdx/mr-boxington) compiles a workspace crate whose source has changed since the
checkout's last recorded build with private incremental state, and never stores
that result in the shared store. In a fleet checkout crate `mike` always counts
as edited, so the first build compiled it incrementally (the nine incremental
compilations of 5 October) and stored nothing; the second build then missed,
and only the third could restore. The 5 October reports agree: build 1 stored
dependencies only ("0 hits ... 927.8 MiB stored", crate `mike` 1m 56s uncached),
build 2 had 576 hits and 6 misses with crate `mike` compiled (1m 8s).

**Change.** With the opt-in, `scripts/lib/preflight-toolchain.sh` now exports
`MBX_LEARNED_INCREMENTAL=0`, so crate `mike` is compiled and stored like any
dependency. `scripts/test-cx-build-cache` checks that the variable is set.
`one-build.sh` now reads `CARGO_BUILD_JOBS` (default 6).

**Mechanism reproduced on a one-file scratch crate** (mbx 1.22.0, fresh store
each time, `MBX_SUMMARY=full`; cheap enough to run whatever the memory):

| Setting | Build | mbx's lines for the crate |
| --- | --- | --- |
| default | 1, new directory | could not look up 1; 4.3 KiB stored |
| default | 2, source edited | 1 miss; "1 compilations kept their own incremental state, so they were not stored"; 0 B stored |
| default | 3, new directory | 1 miss; 3.7 KiB stored |
| default | 4, new directory | 1 hit |
| `MBX_LEARNED_INCREMENTAL=0` | 1, new directory | could not look up 1; 4.3 KiB stored |
| `MBX_LEARNED_INCREMENTAL=0` | 2, source edited | 1 miss; 3.7 KiB stored |
| `MBX_LEARNED_INCREMENTAL=0` | 3, new directory | 1 hit |

So the edited crate is stored only with the setting off: with the default, a
restore starts at the fourth build (the pattern seen for crate `mike`), with the
setting off at the third build, one build earlier, and the edit build itself
is stored.

### Recorded on crate `mike`, 6 October

Run by the lead on `main` at 52bf4b83, nothing else building, 14 GB or more
available, `CARGO_BUILD_JOBS=6`, a fresh `MBX_CACHE_DIR` each time.

| Build | Second directory's report | Crate `mike` |
| --- | --- | --- |
| `check -p mike --lib` into `target/mbx-c`, then `target/mbx-d` | c: 72 s, 898.9 MiB stored; d: 3 s, 543 hits, 2 misses | **restored** in d (not under slowest uncached; mime_guess 0.4 s was) |
| `one-build.sh` (`--lib --tests`) into `target/mbx-a`, then `target/mbx-b` | a: 120 s, 181.9 MiB stored; b: 48 s, 26 hits, 1 miss | compiled in b: `slowest uncached crates: mike 45.74s` |

So the fix works for the library: a second build directory restores crate
`mike` from a store the first build wrote, from the second build on. The one
miss left is the crate's own test build (`--tests`), which is compiled again in
the second directory; its cause is not established. A seat's narrow loop
(`cx check --lib`) gets the restore; a check with `--tests` does not yet.

## 14 November 2026: why a new worktree rebuilt every workspace crate

On the Mac (mbx 1.22.0, `cx check -p mike --lib`), a new worktree restored
everything when the last build of that command was of the same source: 83 hits,
0 misses. It rebuilt every workspace crate when another checkout had built changed
source in between. That is the everyday case, a branch in the main checkout and a
worktree on main. Omit behaves the same way.

There are two causes. mbx looks a unit up only by a key it predicts from the last
recorded build of the same command. A new checkout inherits those predictions, so
when that build had a different file list for `mike-base` (one added module is
enough), the predicted key misses and `mike-base` compiles again. That costs one
crate. The second cause makes it cost all of them. `mike-base` embeds its checkout
path, through the absolute `.sql` paths that `query_file!` includes. So the
recompiled library differs in bytes from the stored one (mbx: "result was not
stored: local action key already has a different result"), and every crate that
depends on it gets a new key.

`MBX_SHARE_WORKSPACE_ROOT=1` removes the second cause. The same three steps on the
Mac were these: build the commit in worktree A, build A's commit plus one empty
module in worktree B, then build A's commit in a new worktree.

| Setting | New worktree's report | Crates compiled |
| --- | --- | --- |
| unset | 631 hits, 9 misses; 1m 5s compiling | `mike_base`, `mike_launch`, `mike_fleet`, `mike_features`, `mike` and the rest |
| `MBX_SHARE_WORKSPACE_ROOT=1` | 638 hits, 2 misses; 18 s | `mike_base` only (10.4 s), plus `mime_guess` |

The tests that read files through `CARGO_MANIFEST_DIR` (`mike-base`
`analysis::corpus`, including the committed-file comparison) pass with the setting.
The setting is part of every workspace crate's key, so the first build after it
changes compiles the workspace crates once, and a checkout without it (a branch
that has not merged main) keeps separate entries. The test builds of a crate that
reads `CARGO_MANIFEST_DIR` stay keyed to their checkout.

## 22 December 2026: the first build after a break

A build after taking main in was as slow as one from scratch, although an earlier build in the
same checkout had compiled almost the same source.

**Causes.** There were three.

- **The build directory's path.** Each session built in a directory of its own,
  `target/mbx-<session>`. For every crate that has a build script, mbx passes rustc the path of that
  script's output directory (`--remap-path-prefix`), and since #862 that is every large crate. rustc
  drops all of a crate's saved work when an argument differs: `[incremental] completely ignoring cache
  because of differing commandline arguments`. The library of `mike-base` took 45 s from nothing, 8 s
  after a one-word edit in the same directory, and 44 s after one in another directory.
- **The version.** mbx 1.22.0 starts a crate's saved work only when a second edit of that crate is
  compiled. mbx 2.1.0 and later keep it from the first compile on.
- **The setting.** `scripts/cx` turned it on (`MBX_LEARNED_INCREMENTAL`) only from a build
  directory's second build on, so the first build of a session did not record what it compiled.

The first cause hides itself: mbx counts a crate as compiled from saved work when there is some,
whether or not rustc uses it. By that count the second and third fix looked sufficient.
[`docs/DEVELOPMENT.md`](../../docs/DEVELOPMENT.md#builds-and-the-shared-cache) says what to look at.

**Change.** The build directory is `target/mbx-1` for every session, mbx is 2.5.1 on the machines, and the
setting is on from the first build. A build that runs beside another one takes the next number and keeps
no saved work: it would replace that of the checkout, because mbx has one place for both. The number is
chosen when the build's turn at the build gate has come, so builds that only wait share one directory.

With the setting on, mbx keeps a build that starts from saved work private, so nobody could restore a
merge that another checkout had built. `cx_mbx_share_main` therefore removes mbx's notes of which
source each crate was last compiled from (`$MBX_CACHE_DIR/incremental/<checkout>/blake3/*.json`),
and leaves the saved work, on two occasions: the first build in a build directory, and the first
build after the commit the branch shares with `origin/main` changed. mbx takes a crate without a
note for a first compile, which starts from the saved work and goes to the store. Edits after that
stay private, as before.

**Measured** on mike's own commits, 4 processors, `cx nextest run --workspace --no-run`, two jobs (what cx
uses there), one build at a time; `after-merge.sh` repeats it. Seconds, each case once:

| Case | Before: mbx 1.22.0 | Plain Cargo | Now: mbx 2.5.1 |
|---|---|---|---|
| From scratch, at the commit before #841 | 1,249 | still running | 1,071 |
| One-word edit in `mike-features`, new session | 823 | still running | **101** |
| Taking in #841, new session | 1,349 (1) | still running | 889 |

(1) In the same session, and too high: other compiles ran beside it for nine minutes.

The edit compiles 24 crates and targets, 171 s of compiler time. The merge compiles 47, 1,671 s of
compiler time, against 2,028 s for everything from scratch.

**Why a merge like #841 gains little.** #841 changes 42 files in `mike-base`, which every other crate uses.
rustc finds the saved work and then redoes nearly all of it. Seconds per library, mbx 2.5.1 in one
directory and plain Cargo side by side:

| Change in `mike-base` | with | `mike-base` | `mike-launch` | `mike-knowledge` | `mike-runtime` |
|---|---|---|---|---|---|
| from nothing | mbx | 64 | 41 | 17 | 9 |
| | Cargo | 64 | 40 | 18 | 9 |
| one word | mbx | 9 | 5 | 4 | 2 |
| | Cargo | 10 | 5 | 3 | 2 |
| one line inserted | Cargo | 11 | 6 | 3 | 2 |
| one unused struct with derived traits | Cargo | 24 | 17 | 8 | 4 |
| #841 | mbx | 62 | 37 | 18 | 8 |
| | Cargo | 54 | 36 | 17 | 8 |

A new type with trait implementations makes rustc check again everything that asked about those traits,
in every crate above. About 24 of the 32 merges with Rust changes from 13 to 22 December touch
`mike-base`. Taking such a merge in costs about as much as a build of those crates from nothing, with any cache.
What does help is that another checkout restores the result.

**What removes saved work.**

- **Too little free disk.** Below `gc.min_free_size` mbx collects every five minutes instead of every
  hour, and takes the saved work first, whatever its age, and then the store. mbx's own limit is 10% of
  the disk, from 5 to 50 GiB; `scripts/cx` sets 20 GiB on the Mac, which with 41 GiB free was
  emptied after every build (#864), and 60 GiB on omit's data disk (#872). It also happened in the first run of these measurements, on a disk of
  252 GiB: one build of all tests took 30 GB (store 10.8, saved work 10.3, build directory 10.7) and
  left 26, the second checkout's build took the disk below 25 GiB, and within 12 minutes all 10.3 GB of
  the first checkout's saved work was gone. That run was discarded, and `after-merge.sh` now turns
  collection off. On a two-crate project mbx 1.22.0 kept the saved work of the checkout used last and
  removed the rest; 2.5.1 removed everything that no running build used, so a short disk costs more
  with the newer version.
- **The age limit.** `scripts/cx` set 3 days. On a two-crate project a collection removed all of it
  after 4 idle days and none after 2, so a long weekend was enough. The limit is gone; mbx's own is 30 days.
- **The size limit**, 20 GiB for all checkouts together, stays: it holds two checkouts that built
  every test. A third removes the saved work of the one used least recently.

**What it does not solve.**

- A checkout that restored a crate has never compiled it, so it has no saved work of it, and its
  first change of that crate compiles from scratch. rustc ties saved work to the directory it was
  made in; mbx tried to copy it between checkouts and took that out again (1.31).
- Two faults outside these scripts cost more than they should; the measurements above were made with
  both. A changed `.sql` query file makes rustc drop the saved work of its crate (#862, still so with
  #866, fixed by #877). And the `mike-launch` library held its checkout's path, so a second checkout
  compiled it and every crate above it itself, at the same commit: 38 of 678 compilations, which
  are nearly all of the large crates (fixed by #869).
- mbx 1.22.0 with these scripts builds as it did before; the gain needs 2.1.0 or later.

## 22 December 2026: no build profile is fast enough

The question was whether our own machines should build with a profile of their own. It had to
bring a one-line change in the proxy handler under a third of its compile time and add at most
10% to the time a request takes. No profile does both, so nothing changed.

Measured on 557bd2cc on a 4-processor x86_64 cloud machine (Xeon 2.1 GHz, 16 GB) with plain
cargo, four jobs and incremental on. After one full build, one line inside a function body
changes in (a) `mike-features`' proxy handler, (b) `mike-base` or (c) an API handler of crate
`mike`. Ratios are to `release`.

| Build | (a) | (b) | (c) | Request, 1 MB body | Binary |
| --- | --- | --- | --- | --- | --- |
| `release`, incremental | 122 s | 74 s | 49 s | 62.8 ms, 69.1 ms | 244 MB |
| `opt-level = 1` for our own crates, LTO kept | 56 s (0.46) | 63 s (0.86) | 32 s (0.65) | +4% | 218 MB |
| `lto = "off"` | 106 s (0.87) | 68 s (0.92) | 25 s (0.51) | +13% | 259 MB |
| `lto = "off"`, `codegen-units = 16` | 107 s (0.88) | 71 s (0.96) | 59 s (1.21) | +8% | 236 MB |
| `lto = "off"`, `opt-level = 2` for our own crates | 84 s (0.68) | 65 s (0.87) | 21 s (0.44) | +13% | 257 MB |
| `lto = "off"`, `opt-level = 1` for our own crates | 45 s (0.37) | 54 s (0.73) | 16 s (0.33) | +20% | 236 MB |
| `release` linked with mold | 123 s (1.01) | 74 s (1.00) | 52 s (1.07) | not timed | 248 MB |

- `release` is the mean of three runs for (a), 114 to 130 s, and of two for (b) and (c); the
  other rows are one run each.
- About 45 s of (a) is the compiler reading and checking `mike-features`, `mike-lessons` and
  `mike`, which no profile setting shortens. A third of 122 s is 41 s.
- 140 requests per build and session, in rotating order, in two sessions, each against
  `release` in the same session. `release` entered twice differed from itself by 1.5% and 3.7%,
  so the +4% of the second row is no difference.
- The linker takes 1.2 s of each build. Rust already links with `rust-lld` on x86_64 Linux.
