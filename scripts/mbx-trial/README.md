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
- every session in a checkout builds in `target/mbx-1`, because rustc drops a crate's saved
  work when the directory's path changes; a build that starts while one runs there waits for
  it, without a place at the build gate. Each build removes the `mbx-*` directories beside its own in which nothing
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

`scripts/test-cx-build-cache` checks this without mbx.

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
- `after-merge.sh` times the build of every test at a list of commits, in checkouts of its own that
  share a store: after a merge, after an edit (which has to be committed), in a new session and in a second checkout.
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

## 23 December 2026: a second build in the same checkout waits

Since #887 every session of a checkout builds in `target/mbx-1`, but a build that started beside another one
took a directory of its own, `target/mbx-2`, so as not to queue for cargo's lock. It went without the compiler's saved work there,
which belongs to the checkout, and compiled every edited crate and all that use it whole.

Measured with `cx nextest run --workspace --no-run` (every test of mike) on 4 processors and 15 GB, two jobs
for each build. Both sessions start 5 s apart in one checkout, after a one-word edit in `mike-features`. Each
case once, in seconds:

| Two sessions at once | mbx 1.22.0 | mbx 2.5.1 |
|---|---|---|
| A directory each: the first | 240 | 91 |
| **A directory each: the second** | **565** | **587** |
| One directory: the first | 102 | 83 |
| **One directory: the second** | **98** | **79** |
| For comparison, one session alone | 113 | 91 |

The directory of its own also took 8 GB of disk with 1.22.0, and 18 with 2.5.1.

**What waiting costs.** The second session waits as long as the first compiles: at worst a build from scratch,
929 s here with 1.22.0, or the first build on the machine after a merge that changes `mike-base`, 823 s. In
a directory of its own it would compile the same files in that time, so it loses nothing when it wants the
same build. It loses the wait when it only wanted something small, such as `cx check` of one crate.

**Its place at the build gate.** The second session gives its place back while it waits, up to those 929 s, and
asks for a new one when the first has compiled (`cx_mbx_take_turn` in `scripts/lib/preflight-toolchain.sh`). On a
machine with two places a build in a third checkout runs in the meantime. The second session then queues at the
gate again, behind any build that asked before it. When several waited, one gets the turn and the others give their
places back again. The figures above were taken without a gate.

**Tests that still run.** The second session waits for the first one's compile, not for its tests (up to ten seconds
of them when there was nothing to compile). If a file was edited in between, its build replaces test programs that the first session has yet to start, and those then test the
edited code. In a directory of its own it did not. Shown with two test programs of one crate: the second one ran the
other session's edit and failed.

## 23 December 2026: mbx 2.5.1

mbx 1.22.0 starts a crate's saved work only at its second edit, so the first build after a merge and the first edit
after that compiled whole crates. mbx 2.1.0 and later start it at the first compile. The upgrade to 2.5.1 is taken
together with the one folder for each checkout above.

**Measured** on main with #898, on 4 processors and 15 GB, two jobs, `cx nextest run --workspace --no-run` (every test
of mike), each case once, with `after-merge.sh`. The merge is #879, which changes `mike-base`. Seconds:

| Case | mbx 1.22.0 | mbx 2.5.1 |
|---|---|---|
| **First one-word edit after the merge, in a new session** | **647** | **83** |
| The first checkout on the machine takes the merge in | 823 | 543 |
| A second checkout takes the merge in after it | not measured | under 10, all 46 crates restored |
| Two sessions at once in one folder | 102 and 98 | 83 and 79 |
| An edit with nothing beside it | 113 | 91 |
| From scratch | 929 | 1,024 |
| First edit in a new checkout, which restored everything, and the next one | not measured | 512 and 89 |

**What `scripts/cx` does for it.** mbx keeps a crate that was compiled as an edit out of the shared store. It knows an
edit by its notes of what each crate was last compiled from (`$MBX_CACHE_DIR/incremental/<checkout>/blake3/*.json`). So
before the first build after a merge, `cx_mbx_share_main` removes this checkout's notes and leaves its saved work: that
build starts from the saved work and is stored too. mbx promises nothing about these files.
`scripts/test-cx-saved-work` fails when a version keeps them elsewhere.

**Why it needs the one folder.** With 2.5.1, builds with saved work switched on and off restore none of mike's own
crates from each other. A second build in a folder of its own had to go without, and compiled all 64 crates and tests
again: 587 s and 18 GB for the two folders. In one folder every build has it on. `scripts/warm-checkouts` built
without: it now sets `CX_MBX_FOR_OTHERS` and `scripts/cx` decides by the version. The first build in a folder with a
name of its own, such as a deploy's, still goes without.

**What it does not solve.**

- The first edit in a checkout that has only restored mike's crates compiles them whole, because the saved work comes
  from compiling. That is a new checkout, or one from before the swap: 2.5.1 does not use the saved work that 1.22.0
  made. A checkout that compiled them once with 2.5.1 and then restored a merge has it.
- A crate that gained or lost a source file, and no `.sql` file, is not restored in a checkout that built it before.
  Both versions have this fault, and 23 of the last 60 merges with Rust have such a crate. With 2.5.1 the test programs
  that link against the crate compile again as well: an earlier run of such a merge (#878), interrupted by a restart,
  took at least 440 s in the second checkout, against 398 with 1.22.0. On a small project, removing `target/mbx-1`
  before the build restores the crate.
- A merge that changes types all over `mike-base`, such as #841, gains nothing in compiler time: 26 minutes with
  1.22.0, 28 with 2.5.1.
- A checkout that built every test holds 10 GB of saved work from its first build on. The Mac keeps 20 for all
  checkouts together, so two of them.

Not measured: an edit in another crate than `mike-features`, the release build of a deploy, omit, the Mac and deus.
Part of the time with 1.22.0 is waiting: it did not let two large crates compile side by side here, and a machine with
more processors waits less.

### On each machine

Merge first, and take the merge into the main checkout: `scripts/cx` works with both versions, and nothing changes until a machine has 2.5.1. A checkout that has
not taken this merge in yet builds with 2.5.1 too, but in a new folder it goes without saved work and restores none of
mike's own crates from the others. Then on omit, on the Mac and on deus, while no build runs there (infra and ha never
build):

```sh
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  a=mbx-x86_64-unknown-linux-gnu.tar.gz  sum=c5251eafab3ca19d00d87649a7948b38365a346b7531930b1b47ed9abf416f4b ;;
  Linux-aarch64) a=mbx-aarch64-unknown-linux-gnu.tar.gz sum=3c8bf0ceebbc380778d527afbb5cb2b98d99edad244767577ab191df7e960473 ;;
  Darwin-arm64)  a=mbx-aarch64-apple-darwin.tar.gz      sum=26b5f4472faa71fa61f31fe9757d246e66361fac634b9caeec91025d76e1a612 ;;
esac
bin=$(command -v mbx || echo /mnt/data/mbx-trial/bin/mbx); "$bin" --version
{ [ -e "$bin.before" ] || cp -p "$bin" "$bin.before"; } &&
  t=$(mktemp -d) && cd "$t" &&
  curl -fsSLO "https://github.com/jdx/mr-boxington/releases/download/v2.5.1/$a" &&
  echo "$sum  $a" | { sha256sum -c - 2>/dev/null || shasum -a 256 -c -; } &&
  tar -xzf "$a" mbx && cp mbx "$bin.new" && mv "$bin.new" "$bin" && "$bin" --version
```

1. Run the lines above. They keep the old mbx as `mbx.before` and check the download before they replace the mbx that
   `scripts/cx` finds.
2. Expect one build from scratch: 2.5.1 restores nothing that 1.22.0 stored. The first checkout without a build folder
   pays it, 1,024 s for every test on the measuring machine, and the others restore from it. A folder that is built
   already stays built, but its first edit or merge after the swap compiles whole once, because 2.5.1 does not use the
   saved work that 1.22.0 made.
   **On omit, let `scripts/warm-checkouts` do it**, so that no session has to. Its own folder is built already and would
   store nothing, so remove that first. In the main checkout:
   `rm -rf .claude/worktrees/warm/target/mbx-1 && scripts/warm-checkouts`
3. Look at the free disk. Below 60 GiB on omit or 20 on the Mac, mbx 2.5.1 removes all saved work that no running
   build uses.

**To go back:** `bin=$(command -v mbx || echo /mnt/data/mbx-trial/bin/mbx); mv "$bin.before" "$bin"` while no build
runs. The repository needs no change, because `scripts/cx` asks mbx for its version. Folders that are built stay built,
and a new checkout restores what 1.22.0 had stored, as far as the store still holds it (tried both ways on a project of
one crate). To take the code out too, revert the pull request.

The ARM deploy build through cargo-zigbuild was not tested with 2.5.1.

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
