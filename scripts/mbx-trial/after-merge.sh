#!/usr/bin/env bash
# after-merge.sh — times the build of the whole workspace's tests at a list of commits, in
# checkouts of its own that share one mbx store: what a session waits for after it takes main in,
# and what another checkout restores.
#
# USAGE
#   scripts/mbx-trial/after-merge.sh <step>...
#   A step is <checkout>@<commit>[+<session>...]: put the checkout at the commit, then build there
#   as that session (default s1). Several sessions build at the same time, each started 5 s after
#   the one before, and get a line each. A checkout is made at its first step, and steps run one
#   after the other. Scripts from before 22 December 2026 build in a directory named after the
#   session. For example a merge, the next merge in a new session, a second checkout, and two
#   sessions at once:
#     scripts/mbx-trial/after-merge.sh a@2ff83d8a a@1b89b586 a@206bfabb+s2 b@206bfabb a@206bfabb+s3+s4
#
# Every step runs this checkout's scripts/cx and scripts/lib over the commit's sources, with
# whatever is set in the environment: MBX_BIN picks the mbx, MIKE_BUILD_CACHE=cargo
# CARGO_INCREMENTAL=1 is plain cargo.
#
# ENV
#   OUT   where the checkouts, the store and the results go (default: a folder under TMPDIR).
#         An OUT that exists is continued with its store, so a case starts from nothing only in
#         a new one. Keep it on one filesystem, or mbx copies instead of linking.
#
# Needs cargo-nextest on PATH, and disk: 30 GB for the first checkout and about 10 GB for each step
# after it. Watch it, because mbx collects nothing here. Results: $OUT/results.tsv.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
[[ $# -gt 0 ]] || { sed -n '2,/^set -/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//' >&2; exit 2; }
OUT="${OUT:-${TMPDIR:-/tmp}/mbx-after-merge}"
mkdir -p "$OUT/logs"
OUT="$(cd "$OUT" && pwd -P)"
results="$OUT/results.tsv"

export SQLX_OFFLINE=true CARGO_TERM_COLOR=never MBX_DISPLAY=plain MBX_SUMMARY=full CX_NO_SWEEP=1
export MBX_CACHE_DIR="$OUT/store"
# mbx removes saved work first, and then the store, when the disk has less free than it wants
# (gc.min_free_size, 10% of the disk). One build of all tests can take a small disk there, and
# every later step is then timed without saved work. So nothing is collected here.
export MBX_GC_MIN_FREE_SIZE="${MBX_GC_MIN_FREE_SIZE-none}" MBX_GC_MAX_SIZE="${MBX_GC_MAX_SIZE-200GiB}"
export MBX_GC_INCREMENTAL_MAX_SIZE="${MBX_GC_INCREMENTAL_MAX_SIZE-none}"
export MBX_GC_INCREMENTAL_MAX_AGE="${MBX_GC_INCREMENTAL_MAX_AGE-none}"
unset DATABASE_URL MIKE_SESSION_ID CARGO_TARGET_DIR

size_mb() { if [[ -e "$1" ]]; then du -sm "$1" | cut -f1; else echo 0; fi; }

# build <checkout dir> <session> <log without .log>: one build; writes its seconds and exit status.
build() {
  local started status=0
  started="$(date +%s)"
  MBX_STATS_REPORT="$3.json" CLAUDE_CODE_SESSION_ID="$2" \
    "$1/scripts/cx" nextest run --workspace --no-run --locked > "$3.log" 2>&1 || status=$?
  printf '%s %s\n' "$(($(date +%s) - started))" "$status" > "$3.result"
}

[[ -s "$results" ]] || printf 'step\tseconds\texit\tstore_mb\tstate_mb\ttarget_mb\tfree_gb\tmbx\n' > "$results"
number="$(($(wc -l < "$results")))"
for step in "$@"; do
  checkout="${step%%@*}"
  IFS=+ read -ra sessions <<< "${step#*@}"
  at="${sessions[0]}" sessions=("${sessions[@]:1}")
  [[ ${#sessions[@]} -gt 0 ]] || sessions=(s1)
  dir="$OUT/$checkout"
  [[ -d "$dir" ]] || git -C "$root" worktree add --quiet --detach "$dir" "$at"
  git -C "$dir" checkout --quiet --force --detach "$at"
  cp "$root/scripts/cx" "$dir/scripts/cx"
  cp "$root"/scripts/lib/* "$dir/scripts/lib/"
  (cd "$dir" && cargo fetch --locked --quiet)

  log="$OUT/logs/$number-$checkout-$at" first=1
  for session in "${sessions[@]}"; do
    [[ -n "$first" ]] || sleep 5
    first=""
    build "$dir" "$session" "$log-$session" &
  done
  wait
  sizes="$(printf '%s\t%s\t%s\t%s' "$(size_mb "$OUT/store")" "$(size_mb "$OUT/store/incremental")" \
    "$(size_mb "$dir/target")" "$(df -Pk "$OUT" | awk 'NR == 2 { print int($4 / 1048576) }')")"
  for session in "${sessions[@]}"; do
    read -r seconds status < "$log-$session.result"
    summary="$(grep -E 'mbx\[cache\]: [0-9]+ hits' "$log-$session.log" | tail -1 || true)"
    printf '%s\t%s\t%s\t%s\t%s\n' "$checkout@$at+$session" "$seconds" "$status" "$sizes" "$summary" | tee -a "$results"
    if [[ "$status" -ne 0 ]]; then
      tail -20 "$log-$session.log" >&2
      echo "after-merge: $step failed; see $log-$session.log" >&2
      exit 1
    fi
  done
  number=$((number + 1))
done
