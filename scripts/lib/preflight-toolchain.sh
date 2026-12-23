#!/usr/bin/env bash
# preflight-toolchain.sh — ensure the build accelerators the repo's tooling
# opts in to (sccache, lld) are present, and install them if they are not.
#
# `.cargo/config.toml` itself is stock (a fresh clone builds with plain
# `cargo`). Accelerated callers (scripts/cx, Makefile build/test/lint/install
# targets) inject these via `cargo --config` at invocation time — see
# `compute_accelerator_cargo_args` below:
#   - sccache : `build.rustc-wrapper` (all platforms). Missing -> every cargo
#               invocation dies with `error: process didn't start ... sccache:
#               No such file or directory`.
#   - lld     : linker on `[target.*-apple-darwin]` (macOS only). Missing ->
#               the link step fails. CRITICAL: injects ld64.lld (the Mach-O
#               driver), NOT ld.lld (the ELF driver, which fails with
#               `unable to find library -lSystem`). lld ships in the standalone
#               `brew install lld` formula — `llvm` no longer bundles it.
#
# Source this file and call `ensure_build_toolchain`, or run it standalone
# (`scripts/lib/preflight-toolchain.sh`) — that's what `make bootstrap` does.
#
# Behaviour when a tool is missing:
#   - Homebrew present -> auto-install it (this is the "handle it for the user"
#     path). Set MIKE_SKIP_TOOLCHAIN_BOOTSTRAP=1 to warn-and-continue instead
#     (e.g. CI that provisions the toolchain its own way).
#   - Homebrew absent  -> print manual instructions and return non-zero.
#
# Idempotent and fast: when both tools are present it is two existence tests and
# returns 0, so it is safe to call on every build (cx, start-proxy, make).

# Absolute ld64.lld path injected via --config, by arch. Keep in sync with
# compute_accelerator_cargo_args below.
_expected_lld_path() {
  if [[ "$(uname -m)" == "x86_64" ]]; then
    echo "/usr/local/opt/lld/bin/ld64.lld"   # Intel Homebrew prefix
  else
    echo "/opt/homebrew/opt/lld/bin/ld64.lld" # Apple Silicon Homebrew prefix
  fi
}

# The pinned Rust toolchain (rust-toolchain.toml) is installed by ensure_pinned_rust_toolchain.
# shellcheck source=rust-toolchain.sh
source "$(dirname "${BASH_SOURCE[0]}")/rust-toolchain.sh"

ensure_build_toolchain() {
  local need=()

  ensure_pinned_rust_toolchain || return 1

  # sccache is opt-in (CX_SCCACHE=1, see compute_accelerator_cargo_args), so only
  # that case and `make bootstrap` (--all) require it; a machine without it builds.
  if [[ "${CX_SCCACHE:-0}" == "1" || "${PREFLIGHT_ALL:-0}" == "1" ]]; then
    command -v sccache >/dev/null 2>&1 || need+=(sccache)
  fi

  # lld is only applied by .cargo/config.toml on apple-darwin targets.
  local lld_path=""
  if [[ "$(uname -s)" == "Darwin" ]]; then
    lld_path="$(_expected_lld_path)"
    [[ -x "$lld_path" ]] || need+=(lld)
  fi

  [[ ${#need[@]} -eq 0 ]] && return 0

  if [[ "${MIKE_SKIP_TOOLCHAIN_BOOTSTRAP:-0}" == "1" ]]; then
    printf '⚠  Missing build accelerators: %s (MIKE_SKIP_TOOLCHAIN_BOOTSTRAP=1 set; continuing — the accelerated build may fail)\n' \
      "${need[*]}" >&2
    return 0
  fi

  if ! command -v brew >/dev/null 2>&1; then
    cat >&2 <<EOF
✗ Missing build accelerators requested by scripts/cx / make: ${need[*]}
  Homebrew was not found, so they cannot be installed automatically.

  Install manually, then retry:
    - sccache:  cargo install sccache   (or your package manager)
    - lld:      install LLVM lld. On macOS this needs ld64.lld (the
                Mach-O driver) at $(_expected_lld_path)

  Or, to build WITHOUT the accelerators, run plain \`cargo\` directly instead
  of scripts/cx / make — .cargo/config.toml itself never requires them.
EOF
    return 1
  fi

  printf '==> Installing missing build accelerators via Homebrew: %s\n' "${need[*]}" >&2
  if ! brew install "${need[@]}"; then
    printf '✗ `brew install %s` failed. Install manually and retry.\n' "${need[*]}" >&2
    return 1
  fi

  # Verify lld landed at the exact path the config references — a brew prefix
  # mismatch would otherwise surface later as a confusing link failure.
  if [[ -n "$lld_path" && ! -x "$lld_path" ]]; then
    local actual; actual="$(brew --prefix lld 2>/dev/null)/bin/ld64.lld"
    cat >&2 <<EOF
✗ lld installed, but ld64.lld is not at the path this script expects:
    expected: $lld_path
    actual:   $actual
  Update _expected_lld_path() in scripts/lib/preflight-toolchain.sh to match.
EOF
    return 1
  fi

  printf '✓ Build accelerators ready.\n' >&2
  return 0
}

# Host cargo target triple for the accelerator rustflags injection below.
# Assumes the host triple == the build triple (no cross-compiling here).
_host_target_triple() {
  local host
  host="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
  if [[ -n "$host" ]]; then
    echo "$host"
  elif [[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "x86_64" ]]; then
    echo "x86_64-apple-darwin"
  elif [[ "$(uname -s)" == "Darwin" ]]; then
    echo "aarch64-apple-darwin"
  else
    echo "$(uname -m)-unknown-linux-gnu"
  fi
}

# Populates the global array ACCELERATOR_CARGO_ARGS with `--config key=value`
# pairs for whichever accelerators this machine actually has (call
# ensure_build_toolchain first to install what's missing). Callers splice
# this into a cargo invocation: cargo "${ACCELERATOR_CARGO_ARGS[@]}" <args>.
# Uses `--config`, never the RUSTFLAGS env var — RUSTFLAGS *replaces* config
# rustflags wholesale and would silently drop the committed clippy-deny flags;
# --config merges. sccache is incompatible with incremental compilation, so
# build.incremental=false rides along whenever it's injected — which is why it
# is opt-in (CX_SCCACHE=1): sccache can only hit on an unchanged crate, and
# crates/mike is one 194k-line crate, so in the edit-build-test loop it turned
# every edit into a full non-incremental recompile (issue temet-ai/mike-private#341). Turn it on for
# a fresh checkout whose dependencies are not built yet; leave it off to edit.
compute_accelerator_cargo_args() {
  ACCELERATOR_CARGO_ARGS=()

  if [[ "${CX_SCCACHE:-0}" == "1" ]] && command -v sccache >/dev/null 2>&1; then
    ACCELERATOR_CARGO_ARGS+=(--config "build.rustc-wrapper=\"sccache\"" --config "build.incremental=false")
  fi

  local triple
  triple="$(_host_target_triple)"
  if [[ "$(uname -s)" == "Darwin" ]]; then
    local lld_path
    lld_path="$(_expected_lld_path)"
    if [[ -x "$lld_path" ]]; then
      ACCELERATOR_CARGO_ARGS+=(--config "target.${triple}.rustflags=[\"-C\",\"link-arg=-fuse-ld=${lld_path}\"]")
    fi
  elif command -v ld.lld >/dev/null 2>&1; then
    ACCELERATOR_CARGO_ARGS+=(--config "target.${triple}.rustflags=[\"-C\",\"link-arg=-fuse-ld=lld\"]")
  fi
}

# mbx_bin_path: prints the mbx binary to use, or nothing when there is none.
# MBX_BIN wins when set (a set but missing MBX_BIN means none); then mbx on
# PATH; then the trial install.
mbx_bin_path() {
  local bin="${MBX_BIN:-}"
  if [[ -n "$bin" ]]; then
    [[ -x "$bin" ]] && printf '%s\n' "$bin"
    return 0
  fi
  bin="$(command -v mbx 2>/dev/null || true)"
  if [[ -z "$bin" && -x /mnt/data/mbx-trial/bin/mbx ]]; then
    bin=/mnt/data/mbx-trial/bin/mbx
  fi
  [[ -n "$bin" ]] && printf '%s\n' "$bin"
  return 0
}

# mbx_cargo_shim: writes the cargo shim for MBX_BIN and prints its path. A tool that
# runs cargo through CARGO (nextest, cargo-zigbuild) cannot be given CARGO=mbx, because
# mbx reads CARGO to find the real cargo and would call itself without end. A shim like
# the one `mbx setup` installs marks its calls (MBX_CARGO_SHIM_MODE), so mbx then runs
# the real cargo. It is written here, pointing at the mbx found, so every machine,
# checkout and session has it without a setup step and it follows mbx when mbx moves
# or is upgraded.
mbx_cargo_shim() {
  local shim="${XDG_CACHE_HOME:-$HOME/.cache}/mike-cx/bin/cargo" text
  if [[ -z "${MBX_BIN:-}" || "$shim$MBX_BIN" == *"'"* ]]; then
    echo "cx: cannot write mbx's cargo shim: no MBX_BIN, or a quote in $shim or $MBX_BIN" >&2
    return 1
  fi
  text="#!/bin/sh
# Written by scripts/cx: nextest's cargo, so its builds go through mbx without mbx calling itself.
MBX_CARGO_SHIM_MODE=1
MBX_CARGO_SHIM_PATH='$shim'
export MBX_CARGO_SHIM_MODE MBX_CARGO_SHIM_PATH
exec '$MBX_BIN' \"\$@\""
  if [[ ! -x "$shim" || "$(cat "$shim" 2>/dev/null)" != "$text" ]]; then
    mkdir -p "$(dirname "$shim")" &&
      printf '%s\n' "$text" >"$shim.$$" && chmod 755 "$shim.$$" &&
      mv -f "$shim.$$" "$shim" || {
      rm -f "$shim.$$"
      echo "cx: cannot write mbx's cargo shim ($shim)" >&2
      return 1
    }
  fi
  printf '%s\n' "$shim"
}

# The cargo subcommands mbx caches. Anything else mbx runs as plain cargo, and
# plain cargo must never write into an mbx build directory (read-only hard
# links into the store), so those are never sent through mbx. nextest builds its
# test binaries through mbx (scripts/cx sets CARGO to a cargo shim that runs mbx) and only runs them.
MBX_CACHED_SUBCOMMANDS=" build check clippy test nextest "
# What scripts/cx sends through mbx without being asked: all of them, except build
# when MIKE_BUILD_IDENTITY=git asks for the commit to be compiled in (make install,
# the release scripts), which plain cargo in target/ does.
MBX_AUTO_SUBCOMMANDS=" build check clippy test nextest "

# cx_cargo_subcommand <cargo args…>: the cargo subcommand, skipping a leading
# +toolchain. Prints nothing when the first word is an option.
cx_cargo_subcommand() {
  local first="${1:-}"
  [[ "$first" == +* ]] && first="${2:-}"
  [[ "$first" == -* ]] && first=""
  printf '%s\n' "$first"
}

# cx_profile_dir <cargo args…>: the directory in the build directory that cargo builds these arguments
# in, one for each profile.
cx_profile_dir() {
  local profile=dev option=--profile
  # nextest's own --profile picks its test settings.
  [[ "$(cx_cargo_subcommand "$@")" == nextest ]] && option=--cargo-profile
  while (( $# )); do
    case "$1" in
      --) break ;;
      -r | --release) profile=release ;;
      "$option") profile="${2:-}" ;;
      "$option"=*) profile="${1#*=}" ;;
    esac
    shift
  done
  case "$profile" in dev | test) profile=debug ;; bench) profile=release ;; esac
  printf '%s\n' "$profile"
}

# cx_mbx_take_turn <repo_root> <gate class> <cargo args…>: takes a place at the machine's build gate
# (heavy-build.sh), and returns with it when no other build compiles this profile in target/mbx-1.
# While one does, it gives the place back, so that other checkouts can build, waits for cargo's lock
# without one (ps shows "flock <checkout>/target/mbx-1/debug/.cargo-lock true"), and asks again.
#
# Builds that waited wake together, and cargo needs seconds to start and take its lock. So the first of
# them holds .cx-turn-<profile> until cargo has it, and the others wait again, for that lock first.
#
# Cargo itself waits, with the place, where flock is not installed (the Mac, whose gate has one place,
# so two builds never meet) and in a build inside another one, whose place is not its own to give back.
cx_mbx_take_turn() {
  local class="$2" label="scripts/cx ${*:3}" inside="${BUILD_GATE_HELD:-}" profile lock turn busy said=""
  profile="$(cx_profile_dir "${@:3}")"
  lock="$1/target/mbx-1/$profile/.cargo-lock"
  turn="$1/target/mbx-1/.cx-turn-$profile"
  while :; do
    [[ -z "$class" ]] || heavy_build_acquire "$class" "$label"
    [[ -z "$inside" ]] && command -v flock >/dev/null 2>&1 || return 0
    { exec 8>>"$turn"; } 2>/dev/null || return 0
    # Cargo holds its lock shared for as long as it compiles, so only an exclusive try (flock's
    # default) sees it. 1 is "someone has it"; any other failure is left to cargo.
    busy=0
    flock -n 8 || busy=$?
    if (( busy == 0 )) && [[ -e "$lock" ]]; then flock -n "$lock" true 8>&- || busy=$?; fi
    if (( busy != 1 )); then
      cx_mbx_hold_turn "$lock" </dev/null >/dev/null 2>&1 5>&- 6>&- 7>&- &
      exec 8>&-
      return 0
    fi
    exec 8>&-
    if [[ -n "$class" ]]; then
      heavy_build_release
      # The gate lets a build pass that says it is inside another one, and this one no longer is.
      unset BUILD_GATE_HELD
    fi
    [[ -n "$said" ]] || echo "cx: waits for the build in ${lock%/.cargo-lock}, without a place at the build gate" >&2
    said=1
    flock "$turn" true || true
    [[ ! -e "$lock" ]] || flock "$lock" true || true
  done
}

# cx_mbx_hold_turn <cargo's lock>: runs beside the build with the turn's lock on descriptor 8, and ends
# when cargo has its own lock, when the build is over, or after ten seconds. Cargo has its lock for some
# 25 ms when there is nothing to compile, which can fall between two looks, and the session then runs its
# tests: nobody should wait long for those. When cargo needs longer than that to start, builds that
# waited meet at its lock. It holds no place at the gate (descriptors 5 to 7).
cx_mbx_hold_turn() {
  local end=$((SECONDS + 10))
  while (( SECONDS < end )) && kill -0 "$$" 2>/dev/null; do
    [[ ! -e "$1" ]] || flock -n "$1" true 8>&- || return 0
    sleep 0.02 8>&-
  done
}

# cx_mbx_enter_slot <repo_root>: called when the build's turn has come. Every build of a checkout goes
# into target/mbx-1. The path must stay the same from session to session: mbx passes rustc the path
# of each crate's build script output, and rustc drops all of a crate's saved work when an argument
# differs.
#
# A build beside another one waits for it (cx_mbx_take_turn). When both want the same build, it then
# finds it done: 98 s after an edit, where a directory of its own took 565 and slowed the other
# build down (scripts/mbx-trial/README.md, 23 December 2026). It waits as long as the first build
# compiles, not while that one runs its tests. So if a file was edited in between, it replaces test
# programs that the first session has yet to start.
#
# It then decides whether mbx compiles from the compiler's saved work. A build that does keeps what
# it compiles out of the shared store, but the first build in a new directory, and the first after
# main was taken in, is one that the next checkout of that commit should restore. mbx 2.1.0 and
# later can do both (cx_mbx_share_main); with an older one, those builds go without saved work, and
# so does every build with CX_MBX_FOR_OTHERS set (scripts/warm-checkouts), which compiles one commit
# for the other checkouts in many builds. From 2.1.0 on no build in target/mbx-1 goes without: 2.5.1
# restores nothing of this workspace between builds with and without saved work.
cx_mbx_enter_slot() {
  export CARGO_TARGET_DIR="$1/target/mbx-1"
  if [[ -n "${CX_MBX_LEARNED_BY_RULE:-}" ]]; then
    local same_main=""
    CX_MBX_BASE="$(git -C "$1" merge-base HEAD origin/main 2>/dev/null || echo unknown)"
    # What is compiled for others need not be on main.
    [[ -z "${CX_MBX_FOR_OTHERS:-}" ]] || CX_MBX_BASE="$(git -C "$1" rev-parse HEAD)"
    [[ "$(cat "$CARGO_TARGET_DIR/.cx-base" 2>/dev/null)" == "$CX_MBX_BASE" ]] && same_main=1
    MBX_LEARNED_INCREMENTAL=0
    if [[ "$("$MBX_BIN" --version 2>/dev/null)" =~ ^mbx\ ([0-9]+)\.([0-9]+) ]] &&
      (( BASH_REMATCH[1] > 2 || (BASH_REMATCH[1] == 2 && BASH_REMATCH[2] >= 1) )); then
      [[ -n "$same_main" ]] || cx_mbx_share_main "$1"
      MBX_LEARNED_INCREMENTAL=1
    elif [[ -n "$same_main" && -z "${CX_MBX_FOR_OTHERS:-}" ]]; then
      MBX_LEARNED_INCREMENTAL=1
    fi
    export MBX_LEARNED_INCREMENTAL
  fi
  cx_prune_stale_mbx_slots "$CARGO_TARGET_DIR"
}

# cx_mbx_share_main <repo_root>: lets other checkouts restore what this one is about to compile
# from its saved work. mbx notes which sources it last compiled for each crate, and a crate whose
# sources differ from its note is an edit, kept out of the shared store. A crate without a note is
# a first compile, which mbx 2.1.0 and later also start from the saved work and do store. So this
# removes the checkout's notes and leaves the saved work. mbx has no setting for it and promises
# nothing about these files: if a later one keeps its notes elsewhere, nothing is removed and other
# checkouts compile the merge again; scripts/test-cx-saved-work fails then.
cx_mbx_share_main() {
  local root checkout
  root="$(cd "$1" && pwd -P)"
  for checkout in "$MBX_CACHE_DIR"/incremental/*/checkout.json; do
    grep -qF "\"workspace_root\":\"$root\"" "$checkout" 2>/dev/null || continue
    rm -f "$(dirname "$checkout")"/blake3/*.json
  done
}

# cx_mbx_leave_slot <exit status>: writes down which commit of main the directory is built at, when
# everything compiled: tests that failed (nextest's 100) did, and a compile error (101) did not.
cx_mbx_leave_slot() {
  if [[ -n "${CX_MBX_BASE:-}" && ( "$1" == 0 || "$1" == 100 ) ]]; then
    printf '%s\n' "$CX_MBX_BASE" > "$CARGO_TARGET_DIR/.cx-base"
  fi
}

# cx_prune_stale_mbx_slots <build_dir>: stamps <build_dir> as used now, then removes
# the other mbx-* build directories beside it in which nothing has changed for
# CX_MBX_SLOT_MAX_AGE_MIN minutes (default 360): the ones that sessions and builds had of
# their own until 23 December 2026, and any that were named by hand. mbx-deploy* directories
# stay. Each stale directory is renamed first, so no build can start in it, and deleted
# in the background.
cx_prune_stale_mbx_slots() {
  local dir="$1" parent age="${CX_MBX_SLOT_MAX_AGE_MIN:-360}" slot name gone
  parent="$(dirname "$dir")"
  mkdir -p "$dir" && touch "$dir/.cx-used"
  for slot in "$parent"/mbx-* "$parent"/.mbx-stale-*; do
    [[ -d "$slot" && "$slot" != "$dir" ]] || continue
    name="$(basename "$slot")"
    [[ "$name" == mbx-deploy* ]] && continue
    if [[ "$name" == mbx-* ]]; then
      # .guard is the build sweep's: it touches one in every directory each six hours, which kept
      # each nightly run's directory for good.
      [[ -n "$(find "$slot" -maxdepth 4 -name .guard -prune -o -mmin "-$age" -print 2>/dev/null | head -1)" ]] && continue
      gone="$parent/.mbx-stale-$name-$$"
      mv "$slot" "$gone" 2>/dev/null || continue
    else
      gone="$slot"
    fi
    echo "cx: removing $name, a build directory unused for ${age} minutes" >&2
    nohup rm -rf "$gone" >/dev/null 2>&1 &
  done
  return 0
}

# cx_device <path>: the device and mount point of the filesystem that holds <path>,
# from POSIX df, the same on Linux and macOS.
cx_device() {
  df -P "$1" 2>/dev/null | awk 'NR == 2 { print $1, $NF }'
}

# cx_mbx_store_dir <repo_root>: where mbx keeps its store for this checkout. mbx restores
# by hard link or clone only within one filesystem and copies every byte across two, so
# the store is ~/.cache/mike-mbx when that is on the checkout's filesystem, else
# .mbx-store in the main checkout when that is, else ~/.cache/mike-mbx.
cx_mbx_store_dir() {
  local root="$1" home_cache="$HOME/.cache" main root_dev
  mkdir -p "$home_cache"
  root_dev="$(cx_device "$root")"
  if [[ -n "$root_dev" && "$root_dev" != "$(cx_device "$home_cache")" ]]; then
    main="$(dirname "$(env -u GIT_DIR -u GIT_WORK_TREE git -C "$root" rev-parse --path-format=absolute --git-common-dir 2>/dev/null)")"
    if [[ "$main" != . && "$(cx_device "$main")" == "$root_dev" ]]; then
      printf '%s\n' "$main/.mbx-store"
      return 0
    fi
  fi
  printf '%s\n' "$home_cache/mike-mbx"
}

# select_build_cache <repo_root> <named_target_dir> <subcommand>
# Decides whether scripts/cx runs cargo or mbx. Sets CX_CACHE_MODE to mbx or
# cargo and, for mbx, CX_MBX_TARGET to the build directory. Returns non-zero
# with a message on stderr for a combination that would let plain cargo write
# into an mbx build directory.
#   MIKE_BUILD_CACHE=mbx    mbx, into the named directory (any cached subcommand)
#   MIKE_BUILD_CACHE=cargo  plain cargo
#   unset                   mbx for check, clippy, test, nextest and build (not with
#                           MIKE_BUILD_IDENTITY=git) when mbx is installed and no
#                           other build directory was named; else cargo
select_build_cache() {
  local root="$1" named="$2" sub="$3" dir="" in_mbx=0
  CX_CACHE_MODE=cargo
  CX_MBX_TARGET=""
  CX_MBX_AUTO_SLOT=""
  if [[ -n "$named" ]]; then
    dir="$named"
    [[ "$dir" == /* ]] || dir="$root/$dir"
    while [[ "$dir" == */ && "$dir" != "/" ]]; do dir="${dir%/}"; done
    [[ "$(basename "$dir")" == mbx-* ]] && in_mbx=1
  fi
  case "${MIKE_BUILD_CACHE:-}" in
    mbx)
      if [[ "$MBX_CACHED_SUBCOMMANDS" != *" $sub "* ]]; then
        echo "cx: mbx caches only build, check, clippy, test and nextest; it would run '${sub}' as plain cargo inside an mbx build directory. Run it without MIKE_BUILD_CACHE=mbx." >&2
        return 1
      fi
      CX_CACHE_MODE=mbx
      CX_MBX_TARGET="$named"
      ;;
    cargo | plain) ;;
    "")
      if [[ "$MBX_AUTO_SUBCOMMANDS" == *" $sub "* && -n "$(mbx_bin_path)" ]] &&
        ! [[ "$sub" == build && "${MIKE_BUILD_IDENTITY:-}" == git ]] &&
        { [[ -z "$named" || "$dir" == "$root/target" ]] || (( in_mbx )); }; then
        CX_CACHE_MODE=mbx
        if (( in_mbx )); then
          CX_MBX_TARGET="$dir"
        else
          CX_MBX_TARGET="$root/target/mbx-1"
          CX_MBX_AUTO_SLOT=1
        fi
        return 0
      fi
      ;;
    *)
      echo "cx: MIKE_BUILD_CACHE must be mbx, cargo or unset (got '${MIKE_BUILD_CACHE}')" >&2
      return 1
      ;;
  esac
  if [[ "$CX_CACHE_MODE" == cargo ]] && (( in_mbx )); then
    echo "cx: ${named} is an mbx build directory (read-only hard links into the store); plain cargo must not build there. Name another CARGO_TARGET_DIR, or leave it unset." >&2
    return 1
  fi
  return 0
}

# prepare_mbx_build_cache <repo_root> <named_target_dir>
# The mbx path of scripts/cx. Sets MBX_BIN and the
# environment mbx needs, switches sccache off (mbx cannot be combined with it),
# and refuses a build directory that is not named or that is a shared one.
# Returns non-zero with a message on stderr when it cannot continue.
prepare_mbx_build_cache() {
  local root="$1" named="$2"

  if [[ -z "$named" ]]; then
    echo "cx: MIKE_BUILD_CACHE=mbx needs CARGO_TARGET_DIR to name the build directory (for example target/mbx-a)" >&2
    return 1
  fi
  local dir="$named"
  [[ "$dir" == /* ]] || dir="$root/$dir"
  while [[ "$dir" == */ && "$dir" != "/" ]]; do dir="${dir%/}"; done
  if [[ "$dir" == "$root/target" || "$dir" == "$root/target/fleet-check" ]]; then
    echo "cx: MIKE_BUILD_CACHE=mbx refuses ${named}: a build directory used through mbx holds read-only hard links, and this one is built by plain cargo. Name another, such as target/mbx-a" >&2
    return 1
  fi

  local bin
  bin="$(mbx_bin_path)"
  if [[ -z "$bin" ]]; then
    echo "cx: MIKE_BUILD_CACHE=mbx found no mbx: set MBX_BIN, put mbx on PATH, or install it at /mnt/data/mbx-trial/bin/mbx" >&2
    return 1
  fi

  export MBX_BIN="$bin"
  export MBX_CACHE_DIR="${MBX_CACHE_DIR:-$(cx_mbx_store_dir "$root")}"
  export MBX_TARGET_VIEWS=0 MBX_TARGET_SEED=0
  # mbx's own collection stays on (gc.auto, hourly, inside a build): it keeps the store to
  # gc.max_size and frees more when the disk drops below gc.min_free_size. With it off the
  # store reached 567 GB and filled / on 2026-11-16. It only touches mbx's store: with
  # target views and seeding off, no target/ is managed by mbx.
  unset MBX_GC_AUTO
  # By default mbx keeps 10% of the disk free, up to 50 GiB, and empties the store to get there.
  # The Mac has 41 GiB free of 460, so there every build deleted what it had just stored and the
  # next one compiled all dependencies again. omit's data disk also holds the capture database,
  # so builds leave more of it free than the default.
  if [[ -z "${MBX_GC_MIN_FREE_SIZE:-}" ]]; then
    if [[ "$(uname -s)" == Darwin ]]; then
      export MBX_GC_MIN_FREE_SIZE=20GiB
    elif [[ "$MBX_CACHE_DIR" == /mnt/data/* ]]; then
      export MBX_GC_MIN_FREE_SIZE=60GiB
    fi
  fi
  # The first build in a new directory goes to the shared store whole, so the next checkout of
  # the same commit restores it. After that someone is editing here: a workspace crate whose
  # source changed compiles incrementally in this directory and stays out of the store. Without
  # it every edited line recompiles its whole crate. The limits keep that state from filling
  # the disk. scripts/cx decides again when its build starts (cx_mbx_enter_slot).
  if [[ -z "${MBX_LEARNED_INCREMENTAL:-}" ]]; then
    CX_MBX_LEARNED_BY_RULE=1
    MBX_LEARNED_INCREMENTAL=0
    [[ -e "$dir/.rustc_info.json" ]] && MBX_LEARNED_INCREMENTAL=1
  fi
  export MBX_LEARNED_INCREMENTAL
  # The compiler's saved work of all checkouts together, and the least recently used checkout goes
  # first. omit's deploy checkout holds about 6 GiB of it and a worktree up to 10. A limit of three
  # days would remove it over a long weekend, so the age limit is mbx's own default.
  if [[ -z "${MBX_GC_INCREMENTAL_MAX_SIZE:-}" ]]; then
    MBX_GC_INCREMENTAL_MAX_SIZE=20GiB
    [[ "$MBX_CACHE_DIR" == /mnt/data/* ]] && MBX_GC_INCREMENTAL_MAX_SIZE=40GiB
  fi
  export MBX_GC_INCREMENTAL_MAX_SIZE
  export MBX_GC_INCREMENTAL_MAX_AGE="${MBX_GC_INCREMENTAL_MAX_AGE:-30d}"
  # Workspace crates such as mike-base embed their checkout path (query_file! .sql
  # paths), so a recompile in another checkout gives different bytes and every crate
  # above it misses. Sharing the workspace root makes those bytes the same everywhere.
  export MBX_SHARE_WORKSPACE_ROOT=1
  # crates/build_identity.rs gives an mbx build a fixed identity only when it sees
  # this; without it every commit changes crate mike's key and nothing restores.
  export MIKE_BUILD_CACHE=mbx
  export CX_SCCACHE=0
  unset RUSTC_WRAPPER CARGO_BUILD_RUSTC_WRAPPER
  export CARGO_TARGET_DIR="$dir"
}

# Run standalone: `scripts/lib/preflight-toolchain.sh` before every make build
# target (`make preflight`), and with --all to install every accelerator
# including the opt-in sccache (`make bootstrap`).
if [[ "${BASH_SOURCE[0]}" == "${0}" ]]; then
  set -euo pipefail
  [[ "${1:-}" == "--all" ]] && PREFLIGHT_ALL=1
  ensure_build_toolchain
fi
