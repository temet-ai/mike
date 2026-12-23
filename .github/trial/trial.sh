#!/usr/bin/env bash
# Temporary: measures whether main's compiled crates and saved work, kept in GitHub's cache, make
# the Rust jobs shorter. Removed before the pull request is finished.
#
#   trial.sh install                 mbx 2.5.1 (checksum checked) and the cargo stand-in for nextest
#   trial.sh build <part> <label>    compile one job's programs through mbx
#   trial.sh run-library <label>     run the library crates' tests and say how long it took
#   trial.sh pie                     link the library crates' tests without -no-pie
#   trial.sh edit <case>             make one case's change
set -euo pipefail

MBX_VERSION=2.5.1
MBX_SHA256=c5251eafab3ca19d00d87649a7948b38365a346b7531930b1b47ed9abf416f4b
bin="${RUNNER_TEMP:?}/mbx-bin"
shim="$RUNNER_TEMP/mbx-shim/cargo"

install_mbx() {
  mkdir -p "$bin" "$(dirname "$shim")"
  local archive="$RUNNER_TEMP/mbx.tar.gz"
  curl -fsSL -o "$archive" \
    "https://github.com/jdx/mr-boxington/releases/download/v$MBX_VERSION/mbx-x86_64-unknown-linux-gnu.tar.gz"
  echo "$MBX_SHA256  $archive" | sha256sum -c -
  tar -xzf "$archive" -C "$bin" mbx
  cat >"$shim" <<SHIM
#!/bin/sh
MBX_CARGO_SHIM_MODE=1
MBX_CARGO_SHIM_PATH='$shim'
export MBX_CARGO_SHIM_MODE MBX_CARGO_SHIM_PATH
exec '$bin/mbx' "\$@"
SHIM
  chmod +x "$shim"
  "$bin/mbx" --version
}

run_library() {
  local start=$SECONDS status=0
  CARGO="$shim" cargo-nextest nextest run --workspace --exclude mike --exclude mike-mcp --profile ci \
    >"$RUNNER_TEMP/run.log" 2>&1 || status=$?
  say "$1 run $((SECONDS - start)) s, exit $status: $(grep -E 'Summary' "$RUNNER_TEMP/run.log" | tail -1)"
}

# Plain cargo: no compiled crate of mike's is kept, only the dependencies and the compiler's saved
# work, so every crate of mike's is compiled again from the files that are there.
plain() {
  local part=$1 label=$2 start=$SECONDS args
  export CARGO_INCREMENTAL=1
  set -f
  case $part in
    tests) plain library "$label" && plain units "$label" && plain integration "$label" && return ;;
    library) args="--workspace --exclude mike --exclude mike-mcp" ;;
    units) args="-p mike-unify -p mike -p mike-mcp --lib --bins" ;;
    integration) args="-p mike-unify -p mike -p mike-mcp --test *[!r]" ;;
    lint)
      cargo clippy --all-targets --keep-going -- -D warnings -D clippy::complexity \
        -D clippy::cognitive_complexity -D clippy::too_many_arguments -D clippy::too_many_lines
      say "$label plain clippy $((SECONDS - start)) s"
      start=$SECONDS
      cargo check --workspace --bins
      say "$label plain check-bins $((SECONDS - start)) s"
      return
      ;;
  esac
  # shellcheck disable=SC2086
  cargo nextest run $args --profile ci --no-run
  say "$label plain $part $((SECONDS - start)) s"
}

keep_saved_work() {
  mv target/debug/incremental "$RUNNER_TEMP/incremental"
  cargo clean --workspace
  mkdir -p target/debug && mv "$RUNNER_TEMP/incremental" target/debug/incremental
  say "$1 kept: $(du -sm target/debug/* | tr '\n\t' '; ')"
}

sqlx_database() {
  timeout 300 bash -c 'until [ -e "$RUNNER_TEMP/test-db.ready" ]; do sleep 1; done' || { cat "$RUNNER_TEMP/test-db.log"; exit 1; }
  docker exec mike-test-pg psql -U postgres -c "CREATE DATABASE claude_proxy_ci"
  docker exec mike-test-pg psql -U postgres -d claude_proxy_ci -c "CREATE EXTENSION pg_stat_statements"
  cargo sqlx migrate run --source crates/mike-base/src/store/persistence/migrations
}

run_sqlx() {
  local start=$SECONDS status=0
  cargo sqlx prepare --workspace --check -- --all-targets || status=$?
  say "$1 sqlx $((SECONDS - start)) s, exit $status"
}

say() { echo "TRIAL $*" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"; }

build() {
  local part=$1 label=$2 start=$SECONDS args
  set -f
  case $part in
    all) args="--workspace" ;;
    library) args="--workspace --exclude mike --exclude mike-mcp" ;;
    units) args="-p mike-unify -p mike -p mike-mcp --lib --bins" ;;
    integration) args="-p mike-unify -p mike -p mike-mcp --test *[!r]" ;; # every test but mike-unify's `never`
    lint)
      "$bin/mbx" clippy --all-targets --keep-going -- -D warnings -D clippy::complexity \
        -D clippy::cognitive_complexity -D clippy::too_many_arguments -D clippy::too_many_lines
      say "$label clippy $((SECONDS - start)) s"
      start=$SECONDS
      "$bin/mbx" check --workspace --bins
      say "$label check-bins $((SECONDS - start)) s"
      return
      ;;
  esac
  # shellcheck disable=SC2086
  CARGO="$shim" cargo-nextest nextest run $args --profile ci --no-run
  say "$label $part $((SECONDS - start)) s"
}

# mbx stores no program that is linked with an argument it does not know, and -no-pie is one, so
# the unit tests of the library crates would never be restored.
pie() {
  sed -i 's/    if in_ci && on_linux {/    if false \&\& in_ci \&\& on_linux {/' crates/test_executable.rs
  grep -q 'if false && in_ci' crates/test_executable.rs
  git update-index --assume-unchanged crates/test_executable.rs
  # mbx keeps no saved work that holds a value the program does not, and a unit-test program does
  # not hold this one, so those programs would always be compiled from nothing.
  local file
  for file in $(git grep -lF 'const _: &str = env!("QUERY_FILES_DIGEST");' -- 'crates/*/src/lib.rs'); do
    sed -i 's/^const _: &str = env!("QUERY_FILES_DIGEST");/#[cfg(not(test))]\n&/' "$file"
    git update-index --assume-unchanged "$file"
  done
}

edit() {
  case $1 in
    none) return ;;
    base-body) sed -i 's/Shape::Status => "status"/Shape::Status => "status "/' crates/mike-base/src/lesson_shape.rs ;;
    mike-body) sed -i "s/if c.is_ascii() { c } else { '-' }/if c.is_ascii() { c } else { '_' }/" crates/mike/src/api/handlers/listing.rs ;;
    test-only) printf '\n#[test]\nfn cache_trial_extra_test() {\n    assert_eq!(2 + 2, 4);\n}\n' >>crates/mike/tests/integration/connection_info.rs ;;
    pr-*) git apply -R ".github/trial/$1.patch" ;;
    *) echo "unknown case $1" >&2; exit 2 ;;
  esac
  git diff --quiet && { echo "case $1 changed nothing" >&2; exit 3; }
  git diff --stat | tail -1
}

case ${1:-} in
  install) install_mbx ;;
  build) build "$2" "$3" ;;
  edit) edit "$2" ;;
  pie) pie ;;
  run-library) run_library "$2" ;;
  sqlx-database) sqlx_database ;;
  sqlx) run_sqlx "$2" ;;
  plain) plain "$2" "$3" ;;
  keep-saved-work) keep_saved_work "$2" ;;
  mbx) shift; "$bin/mbx" "$@" ;;
  say) shift; say "$@" ;;
  *) echo "usage: trial.sh install|build|run-library|edit|pie|mbx|say" >&2; exit 2 ;;
esac
