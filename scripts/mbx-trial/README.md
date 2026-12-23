# Building through mbx

`mbx` (github.com/jdx/mr-boxington, 1.22.0) is a build cache for Rust. It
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
`target/mbx-<number>` (`select_build_cache` in `scripts/lib/preflight-toolchain.sh`),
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
- every session in a checkout builds in `target/mbx-1`, because rustc drops a crate's saved
  work when the directory's path changes; a build that starts while one runs there takes the
  next number. Each build removes the `mbx-*` directories beside its own in which nothing
  changed for six hours (`CX_MBX_SLOT_MAX_AGE_MIN`, default 360; `mbx-deploy*` stay);
- sccache and `RUSTC_WRAPPER` are off, and the lld `--config` arguments cx adds
  for plain cargo are not passed;
- `MBX_TARGET_VIEWS=0` and `MBX_TARGET_SEED=0` are set, so mbx never moves,
  links or collects a real `target/`;
- mbx's automatic collection stays on (`gc.auto`): a build trims the store to
  `gc.max_size` once an hour, and further when the disk has less free than
  `gc.min_free_size`. With it off the store reached 567 GB and filled `/` on
  16 November 2026;
- `MBX_SHARE_WORKSPACE_ROOT=1` is set, so a workspace crate compiles to the same
  bytes in every checkout (see "14 November 2026" below).

- `crates/mike/build.rs` gives the build a fixed identity (sha, short sha and
  time `mbx-build`, dirty `false`) instead of the commit and the clock. Without
  it the compile key of crate `mike` changed on every build and mbx reported
  "compiler environment input changed: MIKE_BUILD_SHA". A build without the
  opt-in reports the real commit as before.

## Diagnose disk pressure before cleaning

Distinguish the shared **mbx store** (`MBX_CACHE_DIR`, normally
`~/.cache/mike-mbx`) from a checkout's **build directory** (`CARGO_TARGET_DIR`,
such as `target/mbx-<number>`). They have different owners and cleanup paths.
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
- `after-merge.sh` times the build of every test at a list of commits, in checkouts of its own that
  share a store: after a merge, after an edit, in a new session and in a second checkout.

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

## 23 December 2026: mbx 2.5.1, measured and not taken

> **Being measured again, 03:50 UTC on 23 December; the decision below is open.** On main with #898, each once and
> clean, with mbx 2.5.1: from scratch 1,024 s, a new second checkout 21 s, the first checkout takes in #879 543 s,
> **the second checkout takes it in after that 10 s (46 crates restored, none compiled)**, the first edit after the
> merge 83 s. Two builds at once in one checkout, after one more edit: 91 s for the first session, 587 s for the
> second, which compiled all 64 of mike's own crates and tests again and took 18 GB of disk; the next edit after it 91 s.
> When the second session waits in the first one's folder instead (`CARGO_TARGET_DIR=target/mbx-1`), 83 s and 79 s. In a
> new checkout at the merge (17 s), the first edit takes 512 s and the second 89 s. All of it with mbx 1.22.0 is
> still missing.
>
> - The slow second checkout after #878 below comes from a fault that both versions have: a crate that gained or lost
>   a source file, and no `.sql` file, is not restored in a checkout that built it before. 23 of the last 60 merges
>   with Rust have such a crate. On a small project, removing `target/mbx-1` before the build restores it.
> - `scripts/warm-checkouts` (#900) builds with `MBX_LEARNED_INCREMENTAL=0`. Sessions with mbx 2.5.1 would restore
>   none of that, so the upgrade has to change it too.
> - Deploys build in a checkout of their own, and the Mac runs one session build at a time, so only two sessions in one
>   checkout on omit can meet the fault with two builds at once.
> - Swapping the mbx binary compiles nothing in a build folder that exists. Only the first new checkout on a machine
>   builds from scratch.
>
> To carry on: `git cherry-pick 887cf2ad6` on 97ccd90a1 (tag `before`) and on c2062db79 (tag `after`), three one-word edits in `crates/mike-features/src/analysis/phrase_worker.rs` on top of `after` (tags `e1` to `e3`), then `OUT=<new folder> MBX_BIN=<mbx 1.22.0> scripts/mbx-trial/after-merge.sh a@before b@before a@after+s2 b@after+s2 a@e1+s3 a@e2+s4+s5 a@e3+s6` (60 GB of free disk; the two builds at once take 18 of it with mbx 2.5.1); for the upgrade the same with mbx 2.5.1, from a checkout with `git revert --no-commit 44698d917`.

#887 gave every session one build directory. The question was whether mbx 2.5.1 on top of it is worth a build
from scratch on every machine. The bar was a quarter saved in each of three cases: an edit, a merge, and a
second checkout after that merge. It fails the third, and a build beside another one gets much slower.

**What it would change.** mbx 1.22.0 starts a crate's saved work only at its second edit. mbx 2.1.0 and later
start it at the first compile. mbx keeps a build that starts from saved work out of the shared store, so
`scripts/cx` would have to delete mbx's notes of what each crate was last compiled from
(`$MBX_CACHE_DIR/incremental/<checkout>/blake3/*.json`) before the first build after a merge. mbx then stores that
build too, but promises nothing about these files.

**Measured** on 4 processors and 15 GB, two jobs, `cx nextest run --workspace --no-run` (every test of mike built),
each case once, with `after-merge.sh`. `a` and `b` are two checkouts that share a store. Seconds, and minutes of
compiler time in brackets:

| Case | mbx 1.22.0 | mbx 2.5.1 | Time saved |
|---|---|---|---|
| `a` from scratch, before #878 | 1,270 (31) | 1,056 (35) | |
| `b`, a new checkout of the same commit | 22 (0) | 16 (0) | |
| `a` takes in #878, new session | 1,208 (24) | 386 (12) | 68% |
| `a`, first one-word edit in `mike-features` after it, new session | 980 (18) | 101 (2.9) | 90% |
| `a`, the next one-word edit, new session | 140 (2.7) | 148 (3.8) | none |
| `a` takes in #888, new session | 785 (14) | 343 (8) | 56% |
| **`b` takes in #878 after `a`** | 398 (6.5), 3 compiled | **at least 440 (9.6), 20 compiled** | **none** |
| `b` takes in #888 after `a` | 76 (1), 1 compiled | 50 (0.6), 1 compiled | 34% |

#878 changes 51 files, in `mike-base`, `mike-lessons`, `mike-features` and `mike`. #888 changes 6 and leaves `mike-base`
alone.

**Why not.**

- **The second checkout after #878 is slower.** Both versions fail to restore crate `mike`, because it gained a
  source file. 1.22.0 then compiles the same bytes as the first checkout, so what links against `mike` is
  restored. 2.5.1 compiles other bytes, because the two checkouts start from different saved work, so the test
  programs that link against `mike` compile again as well.
- **A build beside another one compiles all of mike's crates from scratch.** With 2.5.1, builds with saved
  work switched on and off restore none of mike's own crates from each other. `scripts/cx` switches it off for the
  build in `target/mbx-2`, which would replace the checkout's saved work otherwise. 1.22.0 restores them. Checked
  through `scripts/cx` on a project of two crates.
- **Merges like #841 gain nothing in compiler time**: 26 minutes with 1.22.0 and 28 with 2.5.1, measured on
  22 December, before #887. It changes 42 files in `mike-base`. Plain Cargo takes 84% of a build from scratch there.
- A checkout that built every test holds 10 GB of saved work from its first build on, so the 20 GiB on the Mac are two
  checkouts.

**When to look again.** When a newer mbx restores a crate that gained a file, and shares builds with saved work
on and off. The first edit after a merge is worth it then: 101 s instead of 980.

**How far to trust the numbers.**

- Part of the time with 1.22.0 is waiting: it charges each compile by the memory it took before, out of one
  share for each processor, so two large crates did not run side by side here. That is 9 to 15 minutes in
  each of the two merges and in the first edit (`permit_wait` in mbx's report). A machine with more processors
  waits less.
  Compiler time has no waiting in it.
- The machine was restarted during "`b` takes in #878" with 2.5.1. 440 s is the time of both parts without what
  was in progress, and small tests ran beside the second part. In the first part, before the restart, 7 crates and
  test programs were already compiled again, against 3 in all with 1.22.0.
- Not measured: an edit in another crate than `mike-features`, the release build of a deploy, omit and the Mac.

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
