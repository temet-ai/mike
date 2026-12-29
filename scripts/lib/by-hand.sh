# shellcheck shell=bash
# by_hand <job> <checkout>: a scheduled job's script calls it once it knows that it runs in
# full. When a person started the script, it is replaced by `mike job run`, which runs the same
# script again with MIKE_JOB_RUN set and records how it ended as a run of the job. A run that mike
# started has MIKE_JOB_RUN already and goes on.
by_hand() {
  local job="$1" checkout="$2" mike="${MIKE_BIN:-}"
  [ "${MIKE_JOB_RUN:-}" != "$job" ] || return 0
  [ -n "$mike" ] || mike="$(command -v mike || true)"
  [ -n "$mike" ] || mike="$HOME/.local/bin/mike"
  if ! "$mike" job run --help >/dev/null 2>&1; then
    echo "$job: this run is not recorded, because no mike with \`mike job run\` was found (set MIKE_BIN)" >&2
    return 0
  fi
  exec "$mike" job run "$job" --root "$checkout"
}
