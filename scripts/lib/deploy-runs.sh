#!/usr/bin/env bash
# deploy-runs.sh — the runs of deploy-proxy.sh on this machine, and which of them goes first.
#
# Every run keeps one file, <pid>.<state>, in <checkout>/.deploy/runs. It holds the start time of
# the process and, once known, the commit it builds:
#
#   ahead                 compiles a pull request ahead of its merge (--ahead), or waits to
#   trial                 a --dry-run
#   queued, building      a --build-only before and after it has read its commit
#   waiting, compiling    a deploy before and after it has read its commit; it has changed nothing
#   installing            a deploy past its build
#   ended                 another run has claimed this one; it stops, and its file says why, and
#                         then when the process started
#
# A state changes by renaming the file, and only one rename of a file succeeds. So a run that has
# been claimed can never go on to install, and one that installs can never be claimed.
#
# A deploy ends every run ahead, and every compile of a commit that its own commit contains. A
# --build-only ends the same, but not a deploy, because it installs nothing in its place. A run
# ahead steps aside for all of them. Each writes its own file before it looks at the others', so of
# two that start together at least one sees the other.
# Tested by scripts/test-deploy-build.

DEPLOY_RUN_STATES=(ahead trial queued building waiting compiling installing ended)
DEPLOY_RUN_ENDED=75

# deploy_run_started <pid>: when that process started, in UTC whatever TZ the caller has; tells it
# from a later process with its number.
deploy_run_started() {
    local at
    at="$(LC_ALL=C TZ=UTC0 ps -o lstart= -p "$1" 2>/dev/null || true)"
    read -r at <<<"${at}" || true
    printf '%s' "${at}"
}

# deploy_run_write <runs> <pid> <state> <line…>: the file appears whole, never half written.
deploy_run_write() {
    local target="${1:?}/${2:?}.${3:?}" part="${1:?}/new.${2:?}.${RANDOM}"
    shift 3
    printf '%s\n' "$@" >"${part}" && mv "${part}" "${target}"
}

# deploy_run_forget <runs> <pid>: removes that run's file, whatever its state.
deploy_run_forget() {
    local state
    for state in "${DEPLOY_RUN_STATES[@]}"; do
        rm -f -- "${1:?}/${2:?}.${state}"
    done
}

# deploy_run_enter <runs> <state>: this process is a run in that state.
deploy_run_enter() {
    mkdir -p "$1"
    deploy_run_forget "$1" "$$"
    deploy_run_write "$1" "$$" "$2" "$(deploy_run_started "$$")"
}

# deploy_run_compiles <runs> <from> <to> <commit>: this run has read its commit and compiles it.
deploy_run_compiles() {
    deploy_run_write "$1" "$$" "$3" "$(deploy_run_started "$$")" "$4"
    rm -f -- "${1:?}/$$.${2:?}"
}

# deploy_run_installs <runs>: from here on no other run ends this one. Returns 1 when one has.
deploy_run_installs() { mv "$1/$$.compiling" "$1/$$.installing" 2>/dev/null; }

# deploy_run_leave <runs>: takes this run off the list. When another run ended it, says why and
# returns 75; deploy-everywhere reads that line.
deploy_run_leave() {
    local runs="$1" why="" i
    if [[ -f "${runs}/$$.ended" ]]; then
        # The reason is written a moment after the claim.
        for (( i = 0; i < 20; i++ )); do
            read -r why 2>/dev/null <"${runs}/$$.ended" || true
            [[ "${why}" == "a deploy "* ]] && break
            sleep 0.1
        done
        echo "==> Ended: ${why}. Nothing was installed." >&2
        deploy_run_forget "${runs}" "$$"
        return "${DEPLOY_RUN_ENDED}"
    fi
    deploy_run_forget "${runs}" "$$"
}

# deploy_run_exit <runs> <status>: the EXIT trap of a run that waits for the lock.
deploy_run_exit() {
    trap '' INT TERM
    trap - EXIT
    deploy_run_leave "$1" || exit $?
    exit "$2"
}

# deploy_runs_in <runs> <state…>: one line, "<pid> <state> <commit>", for each other live run in one
# of these states. The file of a run that is gone is removed.
deploy_runs_in() {
    local runs="${1:?}" file pid state started now commit
    shift
    for state in "$@"; do
        for file in "${runs}"/*."${state}"; do
            [[ -f "${file}" ]] || continue
            pid="${file##*/}" pid="${pid%%.*}" started="" commit=""
            [[ "${pid}" != "$$" && "${pid}" != *[!0-9]* ]] || continue
            { read -r started; read -r commit; } 2>/dev/null <"${file}" || true
            now="$(deploy_run_started "${pid}")"
            if [[ -n "${now}" && "${now}" == "${started}" ]]; then
                printf '%s %s %s\n' "${pid}" "${state}" "${commit}"
            elif [[ -n "${now}" && -n "${started}" ]] || ! kill -0 "${pid}" 2>/dev/null; then
                rm -f -- "${runs:?}/${pid:?}.${state:?}"
            fi
        done
    done
}

# deploy_run_tree <pid…>: these processes and everything they started, one per line.
deploy_run_tree() {
    ps -axo pid=,ppid= | awk -v roots="$*" '
        { parent[$1] = $2 }
        END {
            n = split(roots, r, " "); for (i = 1; i <= n; i++) if (r[i] in parent) mine[r[i]] = 1
            do { more = 0; for (p in parent) if (!(p in mine) && (parent[p] in mine)) { mine[p] = 1; more = 1 } } while (more)
            for (p in mine) print p
        }' | sort -n
}

# deploy_run_alive <pid…>: those that still run; one that only waits for its parent to notice is gone.
deploy_run_alive() {
    [[ $# -gt 0 ]] || return 0
    ps -o pid=,stat= -p "$(IFS=,; printf '%s' "$*")" 2>/dev/null | awk '$2 !~ /^Z/ { print $1 }'
}

# deploy_run_end <runs> <pid> <state> <why>: claims that run and stops it with everything it started.
# A compiler outlives a script that is merely killed, and goes on writing to the build folder. So the
# whole tree is halted first, until a second look finds nothing newly started, then told to stop, and
# killed after DEPLOY_RUN_END_SECS (3). Returns 1, having touched nothing, when the run has left that
# state in the meantime.
# shellcheck disable=SC2046,SC2086 # one word per process
deploy_run_end() {
    local runs="${1:?}" pid="${2:?}" tree="" before tries began started
    started="$(deploy_run_started "${pid}")"
    mv "${runs}/${pid}.$3" "${runs}/${pid}.ended" 2>/dev/null || return 1
    deploy_run_write "${runs}" "${pid}" ended "$4" "${started}"
    for (( tries = 0; tries < 10; tries++ )); do
        before="${tree}" tree="$(deploy_run_tree "${pid}")"
        [[ "${tree}" != "${before}" ]] || break
        kill -STOP ${tree} 2>/dev/null
    done
    kill -TERM ${tree} 2>/dev/null
    kill -CONT ${tree} 2>/dev/null
    began="${SECONDS}"
    while tree="$(deploy_run_alive ${tree})"; [[ -n "${tree}" ]]; do
        (( SECONDS - began < ${DEPLOY_RUN_END_SECS:-3} )) || break
        sleep 0.2
    done
    [[ -z "${tree}" ]] || kill -KILL $(deploy_run_tree ${tree}) 2>/dev/null
    deploy_run_forget "${runs}" "${pid}"
}

# deploy_runs_finish <runs>: a run that was itself killed while it ended another leaves that one
# halted, with the deploy lock. Whatever is still there 10 seconds after it was claimed is killed.
deploy_runs_finish() {
    local runs="${1:?}" file pid first second now
    for file in "${runs}"/*.ended; do
        [[ -f "${file}" ]] || continue
        pid="${file##*/}" pid="${pid%%.*}" first="" second=""
        [[ "${pid}" != "$$" && "${pid}" != *[!0-9]* ]] || continue
        perl -e 'exit(time - (stat shift)[9] >= 10 ? 0 : 1)' "${file}" || continue
        # Killed before it could write why: the file is still the one of the run.
        { read -r first; read -r second; } 2>/dev/null <"${file}" || true
        [[ "${first}" == "a deploy "* ]] || second="${first}"
        now="$(deploy_run_started "${pid}")"
        if [[ -n "${now}" && "${now}" == "${second}" ]]; then
            echo "==> Killed a run that was left halted (pid ${pid})"
            # shellcheck disable=SC2046 # one word per process
            kill -KILL $(deploy_run_tree "${pid}") 2>/dev/null
        fi
        deploy_run_forget "${runs}" "${pid}"
    done
}

# deploy_runs_go_first <runs> <state> <repo> <commit>: what a deploy (waiting) or a --build-only
# (queued) of <commit> does to the others, all at the same time.
deploy_runs_go_first() {
    local runs="$1" mine="$2" repo="$3" commit="$4" pid state theirs ending=()
    deploy_runs_finish "${runs}"
    while read -r pid state theirs; do
        if [[ "${state}" == ahead ]]; then
            deploy_run_end "${runs}" "${pid}" "${state}" "a deploy goes first" \
                && echo "==> Ended a build that only compiled ahead (pid ${pid}): a deploy goes first" &
        else
            [[ "${state}" == building || "${mine}" == waiting ]] || continue
            [[ -n "${theirs}" && "${theirs}" != "${commit}" ]] || continue
            git -C "${repo}" merge-base --is-ancestor "${theirs}" "${commit}" 2>/dev/null || continue
            deploy_run_end "${runs}" "${pid}" "${state}" "a deploy of ${commit:0:9}, which contains ${theirs:0:9}, goes first" \
                && echo "==> Ended the compile of ${theirs:0:9} (pid ${pid}), which had installed nothing: this commit contains it" &
        fi
        ending+=("$!")
    done < <(deploy_runs_in "${runs}" ahead building compiling)
    (( ${#ending[@]} == 0 )) || wait "${ending[@]}" 2>/dev/null || true
}

# deploy_lock_try: takes the lock on descriptor 9 if it is free, through flock(1), else perl (macOS
# has no flock of its own). The lock belongs to the descriptor and outlives the helper.
deploy_lock_try() {
    if command -v flock >/dev/null 2>&1; then
        # mike-keep: sh-flock the lock file is in this checkout's .deploy and is only ever locked by deploy-proxy.sh, on descriptor 9, so it ends with that script
        flock -n 9
    else
        perl -MFcntl=:flock -e 'open(my $f, ">>&=", 9) or exit 2; exit(flock($f, LOCK_EX | LOCK_NB) ? 0 : 1)'
    fi
}

# deploy_lock_take <deploy folder> <state> <seconds> <repo> <commit>: enters this process as a run in
# that state (ahead, trial, queued or waiting) and waits for the lock. Returns 0 with the lock, 1 when
# it was not free in time, 3 when a run ahead steps aside. The caller has opened descriptor 9 on
# <deploy folder>/deploy.lock.
deploy_lock_take() {
    local folder="$1" state="$2" wait="$3" repo="$4" commit="$5" since="${SECONDS}" said="" other
    deploy_run_enter "${folder}/runs" "${state}"
    while :; do
        case "${state}" in
            ahead)
                other="$(deploy_runs_in "${folder}/runs" waiting queued compiling building installing)"
                if [[ -n "${other}" ]]; then
                    echo "==> A deploy is under way (pid ${other%% *}): this build ahead steps aside. The deploy after the merge compiles it."
                    return 3
                fi ;;
            waiting | queued) deploy_runs_go_first "${folder}/runs" "${state}" "${repo}" "${commit}" ;;
        esac
        if deploy_lock_try; then
            [[ -z "${said}" ]] || echo "==> The other deploy finished — carrying on with this one."
            return 0
        fi
        if [[ -z "${said}" ]]; then
            said=1
            echo "==> Another deploy is running ($(tail -n1 "${folder}/deploy.lock" 2>/dev/null || true)) — waiting up to ${wait}s for it to finish"
        fi
        if (( SECONDS - since >= wait )); then
            echo "==> The other deploy did not finish within ${wait}s — giving up. Nothing was touched." >&2
            return 1
        fi
        sleep 1
    done
}
