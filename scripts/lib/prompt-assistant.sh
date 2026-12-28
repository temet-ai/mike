#!/usr/bin/env bash
# prompt-assistant.sh — build the prompt assistant (services/prompt-assistant, a Node service) and
# keep the running one on that build.
#
#   sync_prompt_assistant start    scripts/start-proxy.sh: builds it, and starts it when it is down.
#   sync_prompt_assistant update   scripts/deploy-proxy.sh under an installed mike service: the same
#                                  for an assistant that is installed there and runs from this
#                                  checkout. Where none is installed, nothing is built or started.
#
# It is restarted only when it is down, when its code differs from the build recorded at its last
# start (.deploy/prompt-assistant.dist-sha), or when the process is older than that record. A build
# that fails, or a machine without pnpm, leaves the running one alone. That is a warning, never a
# failed deploy: no session's traffic goes through the assistant.
#
# Source it after proxy-runtime.sh, stack-units.sh and managed-service.sh, whose functions it calls.
# It reads PROJECT_ROOT and DEPLOY_DIR, and for `start` also PROMPT_ASSISTANT_PORT, INSPECT_ADDR and
# FORCE. PROMPT_ASSISTANT_STARTED is true afterwards when this call started it.
# Tested by scripts/test-managed-service-deploy.

PROMPT_ASSISTANT_STARTED=false

# One hash over what the assistant runs: every built .js file under <service folder>/dist, and the
# lockfile, which decides the packages it loads. Prints nothing when dist/ is missing or empty.
# The file list is relative to dist/, so the path the checkout was reached by does not count.
prompt_assistant_code_sha() {
    local dir="$1" lib files
    lib="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/sha256.sh"
    [[ -d "${dir}/dist" ]] || return 0
    files="$(cd "${dir}/dist" && find . -type f -name '*.js' | LC_ALL=C sort)"
    [[ -n "${files}" ]] || return 0
    {
        # shellcheck disable=SC2016 # $0 and $@ are the inner shell's
        (cd "${dir}/dist" && printf '%s\n' "${files}" | xargs bash -c 'source "$0" && sha256 "$@"' "${lib}")
        if [[ -f "${dir}/pnpm-lock.yaml" ]]; then sha256 <"${dir}/pnpm-lock.yaml"; fi
    } | sha256
}

# Who keeps the assistant running here: launchd, units (mike-stack-assistant) or nobody.
_prompt_assistant_supervisor() {
    if [[ "$(managed_service_platform)" == launchd ]] && managed_service_installed; then
        echo launchd
    elif stack_units_enabled; then
        echo units
    else
        echo nobody
    fi
}

# The process id of the running assistant, or nothing. $1 = supervisor, $2 = port.
_prompt_assistant_pid() {
    local pid
    case "$1" in
        launchd) pid="$(managed_service_pid assistant)" ;;
        units)   pid="$(unit_main_pid mike-stack-assistant || true)" ;;
        *)       pid="$(lsof -ti ":$2" -sTCP:LISTEN 2>/dev/null | head -n 1 || true)" ;;
    esac
    if [[ "${pid}" =~ ^[1-9][0-9]*$ ]]; then printf '%s\n' "${pid}"; fi
}

# The value of a key of the assistant's launchd agent: EnvironmentVariables.PATH, WorkingDirectory.
_prompt_assistant_agent_value() {
    local file value
    file="$(managed_service_file assistant)"
    [[ -f "${file}" ]] || return 0
    if command -v plutil >/dev/null 2>&1 && value="$(plutil -extract "$1" raw -o - "${file}" 2>/dev/null)"; then
        printf '%s\n' "${value}"
    else
        _managed_service_plist_string "${1##*.}" <"${file}"
    fi
}

# 0 when an assistant is installed here for a deploy to keep current, and it runs from <service
# folder> $2. $1 = supervisor. Says why not otherwise.
_prompt_assistant_updatable() {
    local runs_in=""
    case "$1" in
        launchd) runs_in="$(_prompt_assistant_agent_value WorkingDirectory)" ;;
        units)
            # Units beside an installed service are left as they are unless they run.
            if unit_active mike-stack-assistant; then
                runs_in="$(systemctl --user show -p WorkingDirectory --value mike-stack-assistant.service 2>/dev/null || true)"
            fi ;;
    esac
    if [[ -z "${runs_in}" ]]; then
        echo "==> No prompt assistant is installed here — none is started"
        return 1
    fi
    if [[ ! "${runs_in}" -ef "$2" ]]; then
        echo "==> The prompt assistant runs from ${runs_in}, not from this checkout — leaving it alone"
        return 1
    fi
}

# Build <service folder> $1, output in $2. The PATH of a deploy over ssh or from a service names
# neither pnpm nor node, so the folders the launchd agent names and the usual ones are searched too.
_prompt_assistant_build() {
    (
        PATH="${PATH}:$(_prompt_assistant_agent_value EnvironmentVariables.PATH):${HOME}/.local/bin:${HOME}/.local/share/mise/shims:/opt/homebrew/bin"
        cd "$1" || exit 1
        command -v pnpm || { echo "pnpm is not installed"; exit 1; }
        # CI=true: pnpm replaces a node_modules it cannot use without asking. perl's alarm ends a
        # step that hangs; macOS has no timeout(1).
        step() { CI=true perl -e 'alarm shift; exec @ARGV or exit 127' "${PROMPT_ASSISTANT_BUILD_SECONDS:-300}" "$@"; }
        step pnpm install --frozen-lockfile --prefer-offline && step pnpm run build
    ) </dev/null >"$2" 2>&1 9>&-
}

# 0 when process $1 started before file $2 was written. Both ages are whole seconds, hence the 2.
_prompt_assistant_older_than() {
    local ran written
    ran="$(ps -o etime= -p "$1" 2>/dev/null | tr -d ' ' \
        | awk -F'[-:]' 'NF > 1 { s = $NF + 60 * $(NF-1); if (NF > 2) s += 3600 * $(NF-2); if (NF > 3) s += 86400 * $(NF-3); print s }')"
    written="$(perl -e 'print int(time - (stat shift)[9])' "$2" 2>/dev/null)"
    [[ -n "${ran}" && -n "${written}" ]] && (( ran > written + 2 ))
}

# Wait until the assistant runs as a process other than $3 and answers. $1 = supervisor, $2 = port.
_prompt_assistant_wait() {
    local pid deadline=$(( SECONDS + ${PROMPT_ASSISTANT_WAIT_SECONDS:-30} ))
    while :; do
        pid="$(_prompt_assistant_pid "$1" "$2")"
        if [[ -n "${pid}" && "${pid}" != "$3" ]] \
            && curl --silent --output /dev/null --max-time 2 "http://127.0.0.1:$2/api/assistant/health"; then
            return 0
        fi
        (( SECONDS < deadline )) || return 1
        sleep 0.3
    done
}

# Stop the assistant and start it on what is built. $1 = start or update, $2 = supervisor,
# $3 = service folder, $4 = port, $5 = log, $6 = the process id it had.
_prompt_assistant_restart() {
    local mode="$1" supervisor="$2" dir="$3" port="$4" log="$5" old="$6"
    case "${supervisor}" in
        launchd) managed_service_stop assistant || true ;;
        units)
            [[ "${mode}" == update ]] || install_stack_units
            systemctl --user stop mike-stack-assistant.service 2>/dev/null || true ;;
    esac
    free_port "${port}"
    # Only start-proxy.sh writes the agent: it holds the PATH that node is found on, and a deploy
    # over ssh has a shorter one.
    if [[ "${supervisor}" == launchd && "${mode}" == start ]]; then
        install_assistant_agent "$(cd "${PROJECT_ROOT}" && pwd -P)" "${port}" "${INSPECT_ADDR}" || return 1
    fi
    if [[ -s "${log}" ]]; then mv -f "${log}" "${log}.1"; fi
    echo "==> Starting the prompt assistant on :${port} (log -> ${log#"${PROJECT_ROOT}/"})"
    PROMPT_ASSISTANT_STARTED=true
    case "${supervisor}" in
        launchd) managed_service_restart assistant || return 1 ;;
        units)   unit_start mike-stack-assistant || return 1 ;;
        *)
            # env -u: an inherited session tag would let this session's SessionEnd reap a service
            # every session shares. The rest are the parent Claude Code session's own: the agent
            # this service spawns must never inherit its effort override, its child-session marker
            # or its remote-control bridge and messaging channels. runTurn.ts's env allowlist is
            # the primary guard; this is the belt on top of it.
            ( cd "${dir}" && \
                PROMPT_ASSISTANT_PORT="${port}" \
                INSPECT_URL="http://${INSPECT_ADDR}" \
                nohup env \
                    -u CLAUDE_CODE_SESSION_ID \
                    -u CLAUDE_EFFORT \
                    -u CLAUDE_CODE_CHILD_SESSION \
                    -u CLAUDE_CODE_BRIDGE_SESSION_ID \
                    -u CLAUDE_CODE_MESSAGING_SOCKET \
                    -u CLAUDE_CODE_MESSAGING_TOKEN \
                    -u MAX_THINKING_TOKENS \
                    node dist/server.js >"${log}" 2>&1 9>&- & ) ;;
    esac
    _prompt_assistant_wait "${supervisor}" "${port}" "${old}"
}

# $1 = start or update; see the header. Always returns 0.
sync_prompt_assistant() {
    local mode="$1" dir="${PROJECT_ROOT}/services/prompt-assistant" log="${DEPLOY_DIR}/prompt-assistant.log"
    local stamp="${DEPLOY_DIR}/prompt-assistant.dist-sha" build_log="${DEPLOY_DIR}/prompt-assistant-build.log"
    local supervisor port old new_sha why
    PROMPT_ASSISTANT_STARTED=false
    if [[ ! -d "${dir}" ]]; then
        echo "==> services/prompt-assistant is not in this checkout — skipping the prompt assistant"
        return 0
    fi
    supervisor="$(_prompt_assistant_supervisor)"
    port="${PROMPT_ASSISTANT_PORT:-9985}"
    if [[ "${mode}" == update ]]; then
        _prompt_assistant_updatable "${supervisor}" "${dir}" || return 0
        if [[ "${supervisor}" == launchd ]]; then port="$(_prompt_assistant_agent_value EnvironmentVariables.PROMPT_ASSISTANT_PORT)"; fi
        [[ "${port}" =~ ^[0-9]+$ ]] || port=9985
    fi

    echo "==> Building the prompt assistant"
    mkdir -p "${DEPLOY_DIR}"
    new_sha=""
    if _prompt_assistant_build "${dir}" "${build_log}"; then
        new_sha="$(prompt_assistant_code_sha "${dir}")"
    fi
    if [[ -z "${new_sha}" ]]; then
        echo "==> WARNING: the prompt assistant could not be built, so any that runs stays on its old code. The end of ${build_log#"${PROJECT_ROOT}/"}:" >&2
        tail -n 5 "${build_log}" >&2 || true
        return 0
    fi

    old="$(_prompt_assistant_pid "${supervisor}" "${port}")"
    if [[ -z "${old}" ]]; then
        why="it is not running"
    elif [[ "${mode}" == start && "${FORCE:-false}" == true ]]; then
        why="--force"
    elif [[ ! -f "${stamp}" ]]; then
        why="nothing records which build it runs"
    elif [[ "$(cat "${stamp}")" != "${new_sha}" ]]; then
        why="its code changed"
    elif _prompt_assistant_older_than "${old}" "${stamp}"; then
        why="it started before this build was recorded"
    else
        echo "==> The prompt assistant on :${port} already runs this build — leaving it alone"
        return 0
    fi
    echo "==> The prompt assistant needs a (re)start: ${why}"
    # Recorded before the start: a run cut off in between leaves a process older than the record,
    # which the next run restarts.
    printf '%s' "${new_sha}" >"${stamp}"
    if ! _prompt_assistant_restart "${mode}" "${supervisor}" "${dir}" "${port}" "${log}" "${old}"; then
        rm -f "${stamp}"
        echo "==> WARNING: the prompt assistant did not come back on :${port}. Its log: ${log}" >&2
    fi
    return 0
}

# What deploy-proxy.sh calls once the proxy and the sidecar are up under an installed service.
# start-proxy.sh passes --skip-assistant, because it does the assistant itself afterwards.
update_prompt_assistant() {
    [[ "${SKIP_ASSISTANT:-false}" == true ]] || sync_prompt_assistant update || true
}
