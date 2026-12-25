#!/usr/bin/env bash
# deploy-build.sh — the decisions deploy-proxy.sh makes about building mike, as functions that
# read their input from arguments, so scripts/test-deploy-build can drive them without a build.
#
# A deploy builds through the mbx cache when mbx is installed: every crate is compiled with a
# fixed identity (crates/build_identity.rs, MIKE_BUILD_CACHE=mbx), so a new commit restores the
# crates it did not change instead of recompiling mike-base and everything above it. The commit
# is then written into the staged copy by scripts/lib/stamp_build_identity.py, and the deploy
# refuses a staged binary whose --build-info does not report HEAD.

# shellcheck source=sha256.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/sha256.sh"

# What mike-mcp is built from. It depends on no other crate of this repository.
MCP_BRIDGE_INPUTS=(crates/mike-mcp crates/build_identity.rs crates/build_info.rs Cargo.toml Cargo.lock rust-toolchain.toml)

# mcp_bridge_stamp <checkout> <installed mike-mcp>: one hash over those files as they are now and
# the installed binary. deploy-proxy.sh keeps the one an install leaves; while it still matches,
# there is nothing to build. The commit in the binary cannot say so: it changes with every commit.
# Prints nothing when no mike-mcp is installed.
mcp_bridge_stamp() {
    local repo="$1" installed="$2" lib files
    lib="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/sha256.sh"
    [[ -f "${installed}" ]] || return 0
    files="$(cd "${repo}" && git ls-files --cached --others --exclude-standard -- "${MCP_BRIDGE_INPUTS[@]}" | sort -u)"
    {
        # shellcheck disable=SC2016 # $0 and $@ are the inner shell's
        (cd "${repo}" && printf '%s\n' "${files}" | xargs bash -c 'source "$0" && sha256 "$@"' "${lib}")
        sha256 <"${installed}"
    } | sha256
}

# deploy_build_info_sha <binary>: the source_sha the binary reports with --build-info, printed
# only when it reports a clean tree. Prints nothing for a missing, failing or dirty binary.
deploy_build_info_sha() {
    local bin="$1" info sha
    [[ -x "${bin}" ]] || return 0
    info="$("${bin}" --build-info 2>/dev/null)" || return 0
    printf '%s' "${info}" | grep -qE '"source_dirty"[[:space:]]*:[[:space:]]*false' || return 0
    sha="$(printf '%s' "${info}" \
        | grep -oE '"source_sha"[[:space:]]*:[[:space:]]*"[0-9a-f]{40}"' \
        | grep -oE '[0-9a-f]{40}' | head -n1)"
    printf '%s' "${sha}"
}

# deploy_build_needed <head> <profile> <recorded_commit> <recorded_profile> <live_sha>
# Returns 1 (no build needed) only when the live binary was deployed from HEAD with this
# profile and reports HEAD itself; else 0.
deploy_build_needed() {
    local head="$1" profile="$2" recorded="$3" recorded_profile="$4" live_sha="$5"
    [[ -n "${head}" ]] || return 0
    [[ "${recorded}" == "${head}" && "${recorded_profile}" == "${profile}" ]] || return 0
    [[ "${live_sha}" == "${head}" ]] || return 0
    return 1
}

# deploy_build_cache <mbx_path>: mbx when an mbx binary was found and MIKE_DEPLOY_BUILD_CACHE is
# not cargo; else cargo.
deploy_build_cache() {
    if [[ -n "$1" && "${MIKE_DEPLOY_BUILD_CACHE:-mbx}" != cargo ]]; then
        echo mbx
    else
        echo cargo
    fi
}

# deploy_ahead_commit <repo> <pull request number>: prints a commit that holds main as it will be
# once that pull request is merged. It is made from the two trees, so no checkout is touched. A
# squash merge gives the same tree, so the deploy after it finds every crate compiled. Returns 1,
# printing nothing, when the pull request cannot be fetched, conflicts with main or is on it.
deploy_ahead_commit() {
    local repo="$1" pr="$2" head main tree
    git -C "${repo}" fetch -q origin main "+refs/pull/${pr}/head:refs/build-ahead/${pr}" >&2 || return 1
    head="$(git -C "${repo}" rev-parse "refs/build-ahead/${pr}")"
    main="$(git -C "${repo}" rev-parse origin/main)"
    git -C "${repo}" update-ref -d "refs/build-ahead/${pr}"
    tree="$(git -C "${repo}" merge-tree --write-tree "${main}" "${head}" 2>/dev/null)" || return 1
    [[ "${tree}" != "$(git -C "${repo}" rev-parse "${main}^{tree}")" ]] || return 1
    git -C "${repo}" -c user.name=mike -c user.email=mike@localhost \
        commit-tree "${tree}" -p "${main}" -p "${head}" -m "main with #${pr}, compiled ahead of its merge"
}

# deploy_web_page TREE SHA [LOG]: builds the web page of commit SHA in TREE/frontend/build, which
# crates/mike/build.rs embeds. A page already built there from the same frontend/ is kept: the
# git tree it came from is noted in node_modules, which a clean of TREE leaves alone. The note is
# removed before a build starts, so a build that is cut off is never taken for a finished one.
# Returns 1, with TREE/frontend/build absent and the reason in LOG, when pnpm is missing, a step
# fails or one takes longer than DEPLOY_WEB_PAGE_SECS (300).
deploy_web_page() {
    local page="$1/frontend" log="${3:-/dev/null}" want note
    note="${page}/node_modules/.mike-web-page"
    want="$(git -C "$1" rev-parse --verify -q "$2:frontend")" || return 1
    if [[ ! -L "${page}/build" && -f "${page}/build/index.html" && "$(cat "${note}" 2>/dev/null)" == "${want}" ]]; then
        return 0
    fi
    (
        # A deploy over ssh or from a service has neither folder on its PATH.
        PATH="${PATH}:${HOME}/.local/bin:/opt/homebrew/bin"
        cd "${page}" || exit 1
        rm -f "${note}"
        rm -rf build
        command -v pnpm || { echo "pnpm is not installed"; exit 1; }
        # CI=true: pnpm replaces a node_modules it cannot use without asking. perl's alarm ends a
        # step that hangs; macOS has no timeout(1).
        step() { CI=true perl -e 'alarm shift; exec @ARGV or exit 127' "${DEPLOY_WEB_PAGE_SECS:-300}" "$@"; }
        step pnpm install --frozen-lockfile --prefer-offline && step pnpm run build && [[ -f build/index.html ]]
    ) </dev/null >"${log}" 2>&1 9>&- || { rm -rf "${page}/build"; return 1; }
    printf '%s\n' "${want}" >"${note}"
}
