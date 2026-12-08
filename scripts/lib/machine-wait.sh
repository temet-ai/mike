# shellcheck shell=bash
# The deploy's last step: wait until a machine's mike reports the build just deployed (#628).
#
#   mike_machine_wait_or_fail <mike-bin> <sha> [--self | --machine <name|uuid>] [timeout-secs]
#
# Runs `<mike-bin> machine wait <target> --build <sha> --timeout <secs>`, which exits 0 once
# that machine's newest boot row carries the build and its heartbeat is fresh. Returns 0 when
# it does, 1 with an ERROR line when it times out or the binary cannot be run. The wait is
# skipped, with a notice, only when the binary has no `machine` subcommand (a build from
# before machine state) or no sha is known. The target defaults to --self, the timeout to 180.
# Sourced by deploy-proxy.sh, start-proxy.sh, deploy-arm-local and deploy-ha, and driven by
# scripts/test-deploy-machine-wait against a stub mike.

mike_machine_wait_or_fail() {
    local bin="${1:-}" sha="${2:-}" where=(--self) timeout=180 label="this machine"
    shift 2 2>/dev/null || shift $#
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --self) where=(--self); label="this machine"; shift ;;
            --machine)
                [[ -n "${2:-}" ]] || { echo "==> ERROR: mike_machine_wait_or_fail: --machine needs a name or uuid" >&2; return 1; }
                where=(--machine "$2"); label="$2"; shift 2 ;;
            *) timeout="$1"; shift ;;
        esac
    done
    if [[ -z "${bin}" ]] || ! command -v "${bin}" >/dev/null 2>&1; then
        echo "==> ERROR: cannot wait for ${label} to report its build: no mike binary at '${bin}'" >&2
        return 1
    fi
    if [[ -z "${sha}" ]]; then
        echo "==> No build sha to wait for (no git HEAD); not waiting for ${label}'s machine state"
        return 0
    fi
    if ! "${bin}" machine --help >/dev/null 2>&1; then
        echo "==> ${bin} has no 'machine' command (a build from before machine state); not waiting for ${label} to report ${sha:0:9}"
        return 0
    fi
    echo "==> Waiting up to ${timeout}s for ${label} to report build ${sha:0:9} with a fresh heartbeat"
    if "${bin}" machine wait "${where[@]}" --build "${sha}" --timeout "${timeout}"; then
        echo "==> ${label} reports build ${sha:0:9} and a fresh heartbeat"
        return 0
    fi
    echo "==> ERROR: ${label} did not report build ${sha:0:9} with a fresh heartbeat within ${timeout}s; the deploy is not confirmed" >&2
    return 1
}
