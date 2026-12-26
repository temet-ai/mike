#!/usr/bin/env bash
# deploy-runs.sh — the runs of deploy-proxy.sh on this machine, and which of them goes first.
#
# Every run keeps one file, <pid>.<state>, in <checkout>/.deploy/runs. It holds the start time of
# the process and, once known, the commit it builds:
#
#   ahead       compiles a pull request ahead of its merge (--ahead), or waits to
#   trial       a --dry-run
#   waiting     a deploy that has not read its commit yet
#   compiling   a deploy that has changed nothing yet
#   installing  a deploy past its build
#   ended       another run has claimed this one; it stops, and its file says why
#
# A state changes by renaming the file, and only one rename of a file succeeds. So a run that has
# been claimed can never go on to install, and one that installs can never be claimed.
#
# A deploy ends every run ahead, and every compiling deploy of a commit that its own commit
# contains. A run ahead steps aside for any deploy. Each writes its own file before it looks at
# the others', so of two that start together at least one sees the other.
# Tested by scripts/test-deploy-build.

# deploy_run_started <pid>: when that process started; tells it from a later one with its number.
deploy_run_started() {
    local at
    at="$(LC_ALL=C ps -o lstart= -p "$1" 2>/dev/null || true)"
    read -r at <<<"${at}" || true
    printf '%s' "${at}"
}

# deploy_run_enter <runs> <state>: this process is a run in that state.
deploy_run_enter() {
    mkdir -p "$1"
    rm -f "$1/$$".*
    printf '%s\n' "$(deploy_run_started "$$")" >"$1/new.$$"
    mv "$1/new.$$" "$1/$$.$2"
}

# deploy_run_move <runs> <from> <to>: returns 1 when another run has claimed this one.
deploy_run_move() { mv "$1/$$.$2" "$1/$$.$3" 2>/dev/null; }

# deploy_run_compiles <runs> <commit>: a waiting deploy has read its commit and compiles it.
deploy_run_compiles() {
    printf '%s\n%s\n' "$(deploy_run_started "$$")" "$2" >"$1/$$.waiting"
    deploy_run_move "$1" waiting compiling
}

# deploy_run_ended <runs>: prints why another run ended this one; returns 1 when none did.
deploy_run_ended() { [[ -f "$1/$$.ended" ]] && cat "$1/$$.ended"; }

deploy_run_leave() { rm -f "$1/$$".*; }

# deploy_runs_in <runs> <state…>: one line, "<pid> <state> <commit>", for each other live run in one
# of these states. The file of a run that is gone is removed.
deploy_runs_in() {
    local runs="$1" file pid state started commit
    shift
    for state in "$@"; do
        for file in "${runs}"/*."${state}"; do
            [[ -f "${file}" ]] || continue
            pid="${file##*/}" pid="${pid%%.*}" started="" commit=""
            [[ "${pid}" != "$$" && "${pid}" != *[!0-9]* ]] || continue
            { read -r started; read -r commit; } <"${file}" 2>/dev/null || true
            if [[ -n "${started}" && "$(deploy_run_started "${pid}")" == "${started}" ]]; then
                printf '%s %s %s\n' "${pid}" "${state}" "${commit}"
            else
                rm -f "${file}"
            fi
        done
    done
}

# deploy_run_tree <pid…>: these processes and everything they started.
deploy_run_tree() {
    ps -axo pid=,ppid= | awk -v roots="$*" '
        { parent[$1] = $2 }
        END {
            n = split(roots, r, " "); for (i = 1; i <= n; i++) if (r[i] in parent) mine[r[i]] = 1
            do { more = 0; for (p in parent) if (!(p in mine) && (parent[p] in mine)) { mine[p] = 1; more = 1 } } while (more)
            for (p in mine) print p
        }'
}

# deploy_run_end <runs> <pid> <state> <why>: claims that run and stops it with everything it started.
# A compiler outlives a script that is merely killed, and goes on holding the build folder, so the
# whole tree is told to stop, and killed after DEPLOY_RUN_END_SECS (3). Returns 1, having touched
# nothing, when the run has left that state in the meantime.
deploy_run_end() {
    local runs="$1" pid="$2" left tries="${DEPLOY_RUN_END_SECS:-3}"
    mv "${runs}/${pid}.$3" "${runs}/${pid}.ended" 2>/dev/null || return 1
    printf '%s\n' "$4" >"${runs}/${pid}.ended"
    left="$(deploy_run_tree "${pid}")"
    # shellcheck disable=SC2086 # one word per process
    kill -TERM ${left} 2>/dev/null
    for (( tries *= 5; tries > 0; tries-- )); do
        # shellcheck disable=SC2086
        left="$(deploy_run_alive ${left})"
        [[ -n "${left}" ]] || break
        sleep 0.2
    done
    # shellcheck disable=SC2046,SC2086
    [[ -z "${left}" ]] || kill -KILL $(deploy_run_tree ${left}) 2>/dev/null
    rm -f "${runs}/${pid}".*
}

# deploy_run_alive <pid…>: those that still run; one that only waits for its parent to notice is gone.
deploy_run_alive() {
    [[ $# -gt 0 ]] || return 0
    ps -o pid=,stat= -p "$(IFS=,; printf '%s' "$*")" 2>/dev/null | awk '$2 !~ /^Z/ { print $1 }'
}

# deploy_runs_go_first <runs> <repo> <commit>: what a deploy of <commit> does to the others, all at
# the same time.
deploy_runs_go_first() {
    local runs="$1" repo="$2" commit="$3" pid state theirs ending=()
    while read -r pid state theirs; do
        if [[ "${state}" == compiling ]]; then
            [[ -n "${theirs}" && "${theirs}" != "${commit}" ]] || continue
            git -C "${repo}" merge-base --is-ancestor "${theirs}" "${commit}" 2>/dev/null || continue
            deploy_run_end "${runs}" "${pid}" "${state}" "a deploy of ${commit:0:9}, which contains ${theirs:0:9}, goes first" \
                && echo "==> Ended the deploy of ${theirs:0:9} (pid ${pid}), which had installed nothing: this one contains it" &
        else
            deploy_run_end "${runs}" "${pid}" "${state}" "a deploy goes first" \
                && echo "==> Ended a build that only compiled ahead (pid ${pid}): a deploy goes first" &
        fi
        ending+=("$!")
    done < <(deploy_runs_in "${runs}" ahead compiling)
    (( ${#ending[@]} == 0 )) || wait "${ending[@]}" 2>/dev/null || true
}

# deploy_lock_try <deploy folder>: takes the deploy lock if it is free. With flock it is a lock on
# descriptor 9; without it (macOS) the folder deploy.lock.d with the owner's pid, which the caller
# removes at its end (DEPLOY_LOCK_DIR), and which is taken over once that pid is gone.
deploy_lock_try() {
    local held="$1/deploy.lock.d" pid
    if command -v flock >/dev/null 2>&1; then flock -n 9; return; fi
    if ! mkdir "${held}" 2>/dev/null; then
        pid="$(cat "${held}/pid" 2>/dev/null || true)"
        [[ -n "${pid}" ]] && ! kill -0 "${pid}" 2>/dev/null || return 1
        rm -rf "${held}"
        mkdir "${held}" 2>/dev/null || return 1
    fi
    printf '%s\n' "$$" >"${held}/pid"
    # shellcheck disable=SC2034 # the caller's cleanup reads it
    DEPLOY_LOCK_DIR="${held}"
}

# deploy_lock_take <deploy folder> <state> <seconds> <repo> <commit>: enters this process as a run in
# that state (ahead, trial or waiting) and waits for the lock. Returns 0 with the lock, 1 when it
# was not free in time, 3 when a run ahead steps aside. The caller has opened descriptor 9 on
# <deploy folder>/deploy.lock.
deploy_lock_take() {
    local folder="$1" state="$2" wait="$3" repo="$4" commit="$5" since="${SECONDS}" said="" other
    deploy_run_enter "${folder}/runs" "${state}"
    while :; do
        if [[ "${state}" == ahead ]]; then
            other="$(deploy_runs_in "${folder}/runs" waiting compiling installing)"
            if [[ -n "${other}" ]]; then
                echo "==> A deploy is under way (pid ${other%% *}): this build ahead steps aside. The deploy after the merge compiles it."
                return 3
            fi
        elif [[ "${state}" == waiting ]]; then
            deploy_runs_go_first "${folder}/runs" "${repo}" "${commit}"
        fi
        if deploy_lock_try "${folder}"; then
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
