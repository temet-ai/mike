#!/usr/bin/env bash
# build-sweep.sh — keeps the build sweep installed on a Mac at the deployed commit.
#
# On a Mac launchd runs the sweep (scripts/cargo-sweep-all) every hour from a copy that
# scripts/install-cargo-sweep makes under ~/.local/share/mike/cargo-sweep, so that no checkout's
# branch decides what it deletes. scripts/lib/cargo-sweep-files names every file of that copy, one
# repository path a line: what the sweep loads, the installer, which writes the launchd job, and
# the list itself. The installer, the deploy and scripts/disk-report all read that list.
#
#   build_sweep_installed          succeeds on a Mac that has the sweep's LaunchAgent
#   build_sweep_state <folder>     absent, same or differs: the installed copy against <folder>/scripts
#   renew_build_sweep              for deploy-proxy.sh: installs the sweep of HEAD_SHA when it differs
#
# BUILD_SWEEP_PLATFORM stands in for `uname -s` in tests. Runs in bash 3.2, the Mac's /bin/bash.
# Tested by scripts/test-managed-service-deploy.

build_sweep_installed() {
    [[ "${BUILD_SWEEP_PLATFORM:-$(uname -s)}" == Darwin ]] || return 1
    [[ -f "${HOME}/Library/LaunchAgents/com.dawiddutoit.cargo-sweep.plist" ]]
}

# A file missing from the installed copy counts as a difference, and so does a missing list.
build_sweep_state() {
    local folder="$1" installed="${HOME}/.local/share/mike/cargo-sweep/current" file
    build_sweep_installed || { echo absent; return 0; }
    [[ -s "${folder}/scripts/lib/cargo-sweep-files" ]] || { echo differs; return 0; }
    while IFS= read -r file; do
        cmp -s "${folder}/${file}" "${installed}/${file}" || { echo differs; return 0; }
    done <"${folder}/scripts/lib/cargo-sweep-files"
    echo same
}

# Compare the installed sweep with the files of commit HEAD_SHA and run that commit's installer
# when they differ. The files come from the commit, so uncommitted edits in the checkout are never
# installed. Reads PROJECT_ROOT, HEAD_SHA and DEPLOY_DIR. The proxy is live when this runs, so it
# always returns 0 and only warns on a failure; one is expected when the hourly sweep is running,
# because the installer refuses to replace it then.
renew_build_sweep() {
    build_sweep_installed || return 0
    [[ -n "${HEAD_SHA:-}" ]] || return 0
    local log="${DEPLOY_DIR}/build-sweep.log" export_dir="" result=failed
    if : >"${log}" && export_dir="$(mktemp -d "${TMPDIR:-/tmp}/build-sweep.XXXXXX" 2>>"${log}")" \
        && git -C "${PROJECT_ROOT}" archive --format=tar -o "${export_dir}/scripts.tar" "${HEAD_SHA}" scripts 2>>"${log}" \
        && tar -xf "${export_dir}/scripts.tar" -C "${export_dir}" 2>>"${log}"; then
        if [[ "$(build_sweep_state "${export_dir}")" == same ]]; then
            result=same
        elif "${export_dir}/scripts/install-cargo-sweep" >>"${log}" 2>&1 9>&-; then
            result=renewed
        fi
    fi
    [[ -z "${export_dir}" ]] || rm -rf "${export_dir}"
    case "${result}" in
        renewed) echo "==> The installed build sweep differed from ${HEAD_SHA:0:12} — installed that commit's (${log})" ;;
        failed)
            echo "==> WARNING: the build sweep was not renewed: $(tail -n 1 "${log}" 2>/dev/null)" >&2
            echo "    The one installed before keeps running and the next deploy tries again. Log: ${log}" >&2 ;;
    esac
    return 0
}
