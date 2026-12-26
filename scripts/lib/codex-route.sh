# shellcheck shell=bash
# Sends every Codex session on this machine through mike's sidecar, once a deploy has it running.

# route_codex_through_sidecar <installer>: runs scripts/codex-hooks/install --route for
# ~/.codex, or does nothing when Codex has no config there or was taken out with --unroute. The sidecar may have been started a
# moment ago, so this waits up to 10 s for its port. A failure is a warning, never a failed deploy.
route_codex_through_sidecar() {
    local installer="$1" home="${CODEX_HOME:-$HOME/.codex}"
    local sidecar="http://127.0.0.1:${MIKE_FORWARD_PORT:-9987}"
    [[ -f "${home}/config.toml" ]] || return 0
    curl --silent --fail --output /dev/null --noproxy '*' --max-time 2 \
        --retry 10 --retry-delay 1 --retry-connrefused "${sidecar}/codex/route-health" || true
    "${installer}" --proxy-only --route --unless-off --sidecar "${sidecar}" --codex-home "${home}" \
        || echo "==> WARNING: Codex sessions on this machine may not reach mike; see the line above" >&2
    return 0
}
