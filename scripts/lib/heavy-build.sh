#!/usr/bin/env bash
# heavy-build.sh — this repository's builds go through the machine's build gate, which temet-work
# owns (temet-ai/temet-work, scripts/build-gate; on a machine, run scripts/build-gate/install from
# a temet-work checkout). This file sources the copy that installer put on the machine, so
# scripts/cx, the deploy scripts and nightly share one limit with every other heavy cargo build
# there, plain cargo included. Where the gate is not installed (deus, CI, a new machine), builds
# run without slots: at nice 19 (nice 10 for deploy builds) on half the processors.
#
# The calls this repository makes: heavy_build_run <work|deploy> <command…>; heavy_build_acquire
# <class> and heavy_build_release around a build (scripts/cx); heavy_build_priority [class],
# heavy_build_jobs and heavy_build_is_heavy <subcommand>. BUILD_GATE_LIB names another gate file.
# MIKE_BUILD_JOBS (scripts/deploy-arm-local on deus) sets the job count, as BUILD_GATE_JOBS does.
# heavy_build_memory_jobs [meminfo] is the job count the memory free right now allows: one job per
# 3 GiB of MemAvailable, at least one and at most one per processor (deus runs a 9 GiB Minecraft
# server, and a 4-job build beside it hung the machine on 2026-12-01 and 2026-12-08).

if [[ -n "${MIKE_BUILD_JOBS:-}" && -z "${BUILD_GATE_JOBS:-}" ]]; then
    export BUILD_GATE_JOBS="${MIKE_BUILD_JOBS}"
fi

heavy_build_memory_jobs() {
    local meminfo="${1:-/proc/meminfo}" cpus kib jobs
    cpus="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 1)"
    [[ "${cpus}" =~ ^[0-9]+$ ]] || cpus=1
    kib="$(awk '$1 == "MemAvailable:" { print $2 }' "${meminfo}" 2>/dev/null)"
    [[ "${kib}" =~ ^[0-9]+$ ]] || kib=0
    jobs=$(( kib / (3 * 1024 * 1024) ))
    if (( jobs < 1 )); then jobs=1; fi
    if (( jobs > cpus )); then jobs="${cpus}"; fi
    printf '%s\n' "${jobs}"
}

if [[ -r "${BUILD_GATE_LIB:-${HOME}/.local/share/temet-work/build-gate.sh}" ]]; then
    # shellcheck source=/dev/null
    source "${BUILD_GATE_LIB:-${HOME}/.local/share/temet-work/build-gate.sh}"
else
    HEAVY_BUILD_SUBCOMMANDS=" check clippy build test nextest bench install "

    heavy_build_is_heavy() {
        [[ "${HEAVY_BUILD_SUBCOMMANDS}" == *" ${1:-} "* ]]
    }

    heavy_build_cpus() {
        local n
        n="$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 2)"
        [[ "${n}" =~ ^[0-9]+$ ]] || n=2
        printf '%s\n' "${n}"
    }

    heavy_build_jobs() {
        if [[ -n "${BUILD_GATE_JOBS:-}" ]]; then
            printf '%s\n' "${BUILD_GATE_JOBS}"
        elif [[ -n "${CARGO_BUILD_JOBS:-}" ]]; then
            printf '%s\n' "${CARGO_BUILD_JOBS}"
        else
            local half=$(( $(heavy_build_cpus) / 2 ))
            printf '%s\n' "$(( half > 0 ? half : 1 ))"
        fi
    }

    heavy_build_slice_prefix() { return 0; }

    heavy_build_priority() {
        if [[ "${1:-work}" == deploy ]]; then printf '%s\n' nice -n 10; else printf '%s\n' nice -n 19; fi
        if command -v ionice >/dev/null 2>&1; then
            if [[ "${1:-work}" == deploy ]]; then printf '%s\n' ionice -c 2 -n 7; else printf '%s\n' ionice -c 3; fi
        fi
    }

    heavy_build_acquire() { return 0; }
    heavy_build_release() { return 0; }

    heavy_build_run() {
        local class="${1:-work}" status=0 word prefix=()
        shift
        while IFS= read -r word; do prefix+=("${word}"); done < <(heavy_build_priority "${class}")
        "${prefix[@]}" env "CARGO_BUILD_JOBS=$(heavy_build_jobs)" "$@" || status=$?
        return "${status}"
    }
fi
