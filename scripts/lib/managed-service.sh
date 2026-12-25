#!/usr/bin/env bash
# managed-service.sh — find and drive the background service `mike service install` writes.
#
# On a machine where mike runs as an installed service (launchd agents on macOS, systemd user
# units on Linux) the supervisor owns the proxy process, so a deploy has to replace the binary
# the service file names and restart that service, not start a process of its own. These
# functions read only the environment (HOME, XDG_CONFIG_HOME, XDG_STATE_HOME,
# MANAGED_SERVICE_PLATFORM) and the service definition, so a test can point them at a
# temporary HOME. Only managed_service_pid, managed_service_restart, managed_service_stop and
# managed_service_pins_program call launchctl or systemctl, and only managed_service_program,
# managed_service_log and the plist
# branch call plutil. The cutover functions further down read the globals deploy-proxy.sh sets.
#
# Directory and file names mirror crates/mike-setup/src/service/manager.rs (Manager::from_process),
# the marker mirrors crates/mike-setup/src/service/files.rs (MARKER, is_ours), and the file shapes
# mirror launchd.rs and systemd.rs in the same folder.

MANAGED_SERVICE_MARKER="Managed by mike service install"
# files::is_ours looks for the marker only in the first lines of the file.
MANAGED_SERVICE_MARKER_SCAN_LINES=12

# launchd on macOS, systemd elsewhere. MANAGED_SERVICE_PLATFORM overrides, for tests.
managed_service_platform() {
    if [[ -n "${MANAGED_SERVICE_PLATFORM:-}" ]]; then
        printf '%s\n' "${MANAGED_SERVICE_PLATFORM}"
    elif [[ "$(uname -s)" == "Darwin" ]]; then
        echo launchd
    else
        echo systemd
    fi
}

# $1 = proxy | forward.
managed_service_identifier() {
    case "$(managed_service_platform):$1" in
        launchd:proxy)   echo ai.temet.mike.proxy ;;
        launchd:forward) echo ai.temet.mike.forward ;;
        launchd:assistant) echo ai.temet.mike.assistant ;;
        systemd:proxy)   echo mike.service ;;
        systemd:forward) echo mike-forward.service ;;
        *) return 1 ;;
    esac
}

# The definition file. An XDG_CONFIG_HOME that is not an absolute path is ignored, as in mike.
managed_service_file() {
    local id dir
    id="$(managed_service_identifier "$1")" || return 1
    if [[ "$(managed_service_platform)" == "launchd" ]]; then
        printf '%s\n' "${HOME}/Library/LaunchAgents/${id}.plist"
    else
        case "${XDG_CONFIG_HOME:-}" in
            /*) dir="${XDG_CONFIG_HOME}" ;;
            *)  dir="${HOME}/.config" ;;
        esac
        printf '%s\n' "${dir}/systemd/user/${id}"
    fi
}

# The text of the first <string> that follows <key>$1</key> inside the plist on stdin, with the
# XML escapes launchd.rs applies undone. For ProgramArguments that is the first array element.
_managed_service_plist_string() {
    awk -v key="$1" '
        function unescape(s) {
            gsub(/&lt;/, "<", s); gsub(/&gt;/, ">", s); gsub(/&quot;/, "\"", s)
            gsub(/&apos;/, "'"'"'", s); gsub(/&amp;/, "\\&", s)
            return s
        }
        index($0, "<key>" key "</key>") { want = 1 }
        want && match($0, /<string>[^<]*<\/string>/) {
            print unescape(substr($0, RSTART + 8, RLENGTH - 17))
            exit
        }
        want && /<key>/ && !index($0, "<key>" key "</key>") { want = 0 }
    '
}

# Every <string> of the <array> that follows <key>$1</key> inside the plist on stdin, one per
# line, escapes undone. Strings may share a line, as a hand-edited plist may put them.
_managed_service_plist_array() {
    awk -v key="$1" '
        function unescape(s) {
            gsub(/&lt;/, "<", s); gsub(/&gt;/, ">", s); gsub(/&quot;/, "\"", s)
            gsub(/&apos;/, "'"'"'", s); gsub(/&amp;/, "\\&", s)
            return s
        }
        {
            line = $0
            if (!want) {
                i = index(line, "<key>" key "</key>")
                if (!i) next
                want = 1
                line = substr(line, i + length(key) + 11)
            }
            while (match(line, /<array\/>|<array>|<\/array>|<string>[^<]*<\/string>|<key>[^<]*<\/key>/)) {
                tok = substr(line, RSTART, RLENGTH)
                line = substr(line, RSTART + RLENGTH)
                if (tok == "<array/>" || tok == "</array>") exit
                if (tok == "<array>") { inarr = 1; continue }
                if (tok ~ /^<key>/) { if (!inarr) exit; continue }
                if (!inarr) exit
                print unescape(substr(tok, 9, length(tok) - 17))
            }
        }
    '
}

# The value of top-level string key $2 in plist $1: plutil where it exists (it also reads binary
# plists), else the text reader.
_managed_service_plist_value() {
    local value=""
    if command -v plutil >/dev/null 2>&1; then
        value="$(plutil -extract "$2" raw -o - "$1" 2>/dev/null || true)"
    fi
    [[ -n "${value}" ]] || value="$(_managed_service_plist_string "$2" <"$1")"
    printf '%s\n' "${value}"
}

# The words of the first ExecStart= line of unit file $1, one per line. systemd.rs double-quotes
# a word that holds whitespace; single quotes and backslashes are read as systemd reads them.
_managed_service_unit_words() {
    awk -v sq="'" '
        /^ExecStart=/ {
            line = substr($0, 11); n = length(line); word = ""; have = 0; q = ""
            for (i = 1; i <= n; i++) {
                c = substr(line, i, 1)
                if (c == "\\" && i < n) { word = word substr(line, i + 1, 1); have = 1; i++; continue }
                if (q != "") { if (c == q) q = ""; else word = word c; continue }
                if (c == "\"" || c == sq) { q = c; have = 1; continue }
                if (c == " " || c == "\t") { if (have) print word; word = ""; have = 0; continue }
                word = word c; have = 1
            }
            if (have) print word
            exit
        }
    ' "$1" | while IFS= read -r word; do
        word="${word//%%/%}"
        printf '%s\n' "${word//\$\$/\$}"
    done
}

# 0 when the proxy's definition file exists and is mike's: it carries the marker mike writes, or
# it is the service by name. A hand edit (a wrapper that supplies a key) can drop the marker; the
# launchd Label, or the systemd unit's file name and an ExecStart=, still say whose it is.
managed_service_installed() {
    local file
    file="$(managed_service_file proxy)" || return 1
    [[ -f "${file}" ]] || return 1
    if head -n "${MANAGED_SERVICE_MARKER_SCAN_LINES}" "${file}" 2>/dev/null \
        | grep -qF "${MANAGED_SERVICE_MARKER}"; then
        return 0
    fi
    if [[ "$(managed_service_platform)" == "launchd" ]]; then
        [[ "$(_managed_service_plist_value "${file}" Label)" == "$(managed_service_identifier proxy)" ]]
    else
        grep -q '^ExecStart=' "${file}" 2>/dev/null
    fi
}

# The proxy service's command line, one argument per line: ProgramArguments, or the words of
# ExecStart=. Argument 0 is the program the supervisor starts, which a hand edit may have made a
# wrapper that starts mike.
managed_service_program_arguments() {
    local file i value count=0
    file="$(managed_service_file proxy)" || return 1
    [[ -f "${file}" ]] || return 1
    if [[ "$(managed_service_platform)" != "launchd" ]]; then
        _managed_service_unit_words "${file}"
        return 0
    fi
    if command -v plutil >/dev/null 2>&1; then
        i=0
        while value="$(plutil -extract "ProgramArguments.${i}" raw -o - "${file}" 2>/dev/null)"; do
            printf '%s\n' "${value}"
            i=$((i + 1)); count=$((count + 1))
        done
    fi
    (( count > 0 )) || _managed_service_plist_array ProgramArguments <"${file}"
}

# Which argument of a command line ($1 = argument 0, then the rest) is the mike binary to
# replace. Argument 0 is it when its file name is mike or it answers --build-info; otherwise
# argument 0 is a wrapper and the binary is the first later argument named mike that is an
# executable file. Prints the path; 1 when there is none. Never names the wrapper.
managed_service_resolve_binary() {
    local first="${1-}" arg out
    [[ -n "${first}" ]] || return 1
    if [[ "${first##*/}" == "mike" ]]; then
        printf '%s\n' "${first}"
        return 0
    fi
    if [[ -f "${first}" && -x "${first}" ]]; then
        out="$("${first}" --build-info </dev/null 2>/dev/null || true)"
        if [[ -n "${out}" ]]; then
            printf '%s\n' "${first}"
            return 0
        fi
    fi
    shift
    for arg in "$@"; do
        if [[ "${arg##*/}" == "mike" && -f "${arg}" && -x "${arg}" ]]; then
            printf '%s\n' "${arg}"
            return 0
        fi
    done
    return 1
}

# The mike binary the proxy service runs, which a deploy replaces. Fails, with a message naming
# the service file, when the command line holds no mike binary, so nothing is ever copied over
# a wrapper.
managed_service_program() {
    local file arg args=() value
    file="$(managed_service_file proxy)" || return 1
    [[ -f "${file}" ]] || return 1
    while IFS= read -r arg; do args[${#args[@]}]="${arg}"; done < <(managed_service_program_arguments)
    if value="$(managed_service_resolve_binary "${args[@]+"${args[@]}"}")" && [[ -n "${value}" ]]; then
        printf '%s\n' "${value}"
        return 0
    fi
    echo "managed-service: ${file} starts ${args[0]:-nothing}, and no mike binary is among its arguments." >&2
    echo "  Nothing was copied. Name the mike binary in the file (after any wrapper), or run 'mike service install'." >&2
    return 1
}

# Where the proxy service's output goes: a file path, or the journalctl command that shows it.
managed_service_log() {
    local file value=""
    file="$(managed_service_file proxy)" || return 1
    if [[ "$(managed_service_platform)" == "launchd" ]]; then
        if [[ -f "${file}" ]]; then
            if command -v plutil >/dev/null 2>&1; then
                value="$(plutil -extract StandardOutPath raw -o - "${file}" 2>/dev/null || true)"
            fi
            [[ -n "${value}" ]] || value="$(_managed_service_plist_string StandardOutPath <"${file}")"
        fi
        case "${XDG_STATE_HOME:-}" in
            /*) : "${value:=${XDG_STATE_HOME}/mike/logs/proxy.log}" ;;
            *)  : "${value:=${HOME}/.local/state/mike/logs/proxy.log}" ;;
        esac
        printf '%s\n' "${value}"
    else
        # The unit appends to a file (StandardOutput=append:<path>); say so when it does.
        [[ -f "${file}" ]] && value="$(sed -n 's/^StandardOutput=append://p' "${file}" | head -n1)"
        value="${value//%%/%}"
        if [[ -n "${value}" ]]; then
            printf '%s\n' "${value}"
        else
            echo "journalctl --user -u $(managed_service_identifier proxy)"
        fi
    fi
}

# The process id of a service ($1 = proxy, the default, forward or assistant), or nothing when it
# is not running.
managed_service_pid() {
    local kind="${1:-proxy}" pid=""
    if [[ "$(managed_service_platform)" == "launchd" ]]; then
        pid="$(launchctl print "gui/$(id -u)/$(managed_service_identifier "${kind}")" 2>/dev/null \
            | awk '$1 == "pid" && $2 == "=" { print $3; exit }' || true)"
    else
        pid="$(systemctl --user show -p MainPID --value "$(managed_service_identifier "${kind}")" 2>/dev/null || true)"
    fi
    [[ "${pid}" =~ ^[1-9][0-9]*$ ]] && printf '%s\n' "${pid}"
    return 0
}

# How many seconds launchd gives a service to end before it kills it: ExitTimeOut in its file, or
# launchd's own 20. 0 means no limit there; mike ends itself within 60, so 80 is enough.
managed_service_exit_seconds() {
    local seconds
    seconds="$(plutil -extract ExitTimeOut raw -o - "$(managed_service_file "$1")" 2>/dev/null || true)"
    [[ "${seconds}" == 0 ]] && seconds=80
    [[ "${seconds}" =~ ^[1-9][0-9]*$ ]] || seconds=20
    printf '%s\n' "${seconds}"
}

# Restart one service, or start it when scripts/stop-proxy.sh has unloaded it. On launchd a
# loaded job is registered again (bootout, then bootstrap), never kickstarted: a job can carry a
# code requirement for the binary it was loaded with, and after a deploy replaces that binary
# launchd refuses every spawn of it with exit 78, EX_CONFIG (mike#698). A job bootstrapped again
# carries none. bootout returns before the old process has exited, and until it has, bootstrap
# fails with "5: Input/output error". mike takes up to 40 s to end while model answers are open
# (10 s for connections, 30 s for what it still writes), so bootstrap is retried for as long as
# launchd lets the job end, and 20 s more.
managed_service_restart() {
    local kind="$1" id out deadline
    id="$(managed_service_identifier "${kind}")" || return 1
    if [[ "$(managed_service_platform)" != "launchd" ]]; then
        systemctl --user restart "${id}"
        return
    fi
    if launchctl print "gui/$(id -u)/${id}" >/dev/null 2>&1; then
        launchctl bootout "gui/$(id -u)/${id}" || true
    fi
    deadline=$(( SECONDS + ${MANAGED_SERVICE_BOOTSTRAP_SECONDS:-$(( $(managed_service_exit_seconds "${kind}") + 20 ))} ))
    until out="$(launchctl bootstrap "gui/$(id -u)" "$(managed_service_file "${kind}")" 2>&1)"; do
        if (( SECONDS >= deadline )); then
            printf '%s\n' "${out}" >&2
            return 1
        fi
        sleep 0.5
    done
}

# 0 when launchd holds a code requirement for a service's program ($1 = proxy or forward): its
# properties say "has LWCR". launchd checks it at every spawn, including a KeepAlive respawn
# after a crash, so once the binary is replaced the job cannot start again until it is
# registered again (see managed_service_restart).
managed_service_pins_program() {
    [[ "$(managed_service_platform)" == "launchd" ]] || return 1
    launchctl print "gui/$(id -u)/$(managed_service_identifier "$1")" 2>/dev/null \
        | awk '$1 == "properties" && index($0, "has LWCR") { found = 1 } END { exit !found }'
}

# Stop one service so that its supervisor does not bring it back. It stays stopped until
# managed_service_restart or the next login.
managed_service_stop() {
    local kind="$1" id
    id="$(managed_service_identifier "${kind}")" || return 1
    if [[ "$(managed_service_platform)" != "launchd" ]]; then
        systemctl --user stop "${id}"
    elif launchctl print "gui/$(id -u)/${id}" >/dev/null 2>&1; then
        launchctl bootout "gui/$(id -u)/${id}"
    fi
}

# Ask the mike that listens on a port to stop, and wait until it has ended, before a caller frees
# the port with SIGKILL. mike stores the requests that are open and ends itself within 60 s
# (SHUTDOWN_HARD_DEADLINE_SECS in crates/mike/src/serve/shutdown.rs); killed before that it loses
# them. launchctl bootout returns while mike still does this. Does nothing when nobody listens.
let_mike_finish() {
    local port="$1" pid deadline
    pid="$(lsof -ti ":${port}" -sTCP:LISTEN 2>/dev/null | head -n 1 || true)"
    [[ -z "${pid}" ]] && return 0
    echo "==> Waiting for mike (pid ${pid}) to store what is open and end; it takes 60 s at most"
    kill "${pid}" 2>/dev/null || true
    deadline=$(( SECONDS + ${MIKE_STOP_SECONDS:-70} ))
    while kill -0 "${pid}" 2>/dev/null; do
        (( SECONDS < deadline )) || return 0
        sleep 0.3
    done
}

# For a script that binds mike's own ports: stop here while the installed service runs. Its
# supervisor would restart anything the script killed and take the installation's owner lock
# first. $1 = what the script does, for the message.
refuse_while_service_runs() {
    managed_service_installed || return 0
    [[ -n "$(managed_service_pid)" ]] || return 0
    echo "$1 cannot run beside the installed service $(managed_service_identifier proxy) (pid $(managed_service_pid))." >&2
    echo "  launchd or systemd would restart anything this script stopped. Nothing was touched." >&2
    echo "  Run ./scripts/stop-proxy.sh first, and ./scripts/start-proxy.sh to bring the service back." >&2
    exit 1
}

# Write the launchd agent that keeps the prompt assistant running; launchd has no development
# stack units to do it. $1 = checkout, $2 = port, $3 = inspect address. Reloads only when the
# definition changed.
install_assistant_agent() {
    local root="$1" port="$2" inspect="$3" file rendered
    file="$(managed_service_file assistant)"
    rendered="$(sed -e "s#@PROJECT_ROOT@#${root}#g" -e "s#@PATH@#${PATH}#g" \
        -e "s#@PORT@#${port}#g" -e "s#@INSPECT_ADDR@#${inspect}#g" \
        "${root}/scripts/launchd/ai.temet.mike.assistant.plist.in")"
    [[ -f "${file}" && "$(cat "${file}")" == "${rendered}" ]] && return 0
    managed_service_stop assistant || true
    printf '%s\n' "${rendered}" >"${file}"
}

# The files whose change means the sidecar's code changed. `mike forward serve` is this code,
# linked into the mike binary.
SIDECAR_SOURCES=(crates/proxy-forward crates/mike-setup/src/forward.rs Cargo.lock)

# Wait until the sidecar runs as a process other than $1 and answers on its port.
_wait_for_sidecar() {
    local old="$1" pid deadline=$(( SECONDS + 30 ))
    while (( SECONDS < deadline )); do
        pid="$(managed_service_pid forward)"
        if [[ -n "${pid}" && "${pid}" != "${old}" ]] \
            && curl --silent --output /dev/null --max-time 1 "http://127.0.0.1:${MIKE_FORWARD_PORT:-9987}/"; then
            return 0
        fi
        sleep 0.2
    done
    return 1
}

# Keep the sidecar running and on current code without restarting it for nothing: a restart
# breaks every stream open through it, so it happens only when the sidecar's own code changed
# since the commit recorded at its last restart, when it is down, or when launchd pins its job to
# a binary the deploy replaces (managed_service_pins_program). Run this once the proxy is
# healthy, so the sidecar has somewhere to send traffic. Without a record the commit of the
# previous binary (PREV_BIN) stands in. 0 = up to date, 1 = it did not come back.
sync_service_sidecar() {
    local record="${DEPLOY_DIR}/service-forward.commit" head base="" old
    head="$(git -C "${PROJECT_ROOT}" rev-parse HEAD)"
    old="$(managed_service_pid forward)"
    [[ -f "${record}" ]] && base="$(cat "${record}")"
    [[ -n "${base}" || ! -x "${PREV_BIN}" ]] \
        || base="$("${PREV_BIN}" --version 2>/dev/null | sed -nE 's/.*\(([0-9a-f]{7,}).*/\1/p')"
    if [[ -n "${old}" ]] && managed_service_pins_program forward; then
        echo "==> launchd holds a code requirement for the sidecar's binary and would refuse to start it again"
        echo "    once that binary is replaced — registering it again (open streams through it will retry)"
    elif [[ -n "${old}" ]]; then
        if ! git -C "${PROJECT_ROOT}" cat-file -e "${base:-none}^{commit}" 2>/dev/null; then
            echo "==> Cannot tell which build the sidecar runs. 'mike service restart' puts it on this one." >&2
            return 0
        fi
        if git -C "${PROJECT_ROOT}" diff --quiet "${base}" "${head}" -- "${SIDECAR_SOURCES[@]}"; then
            echo "==> The sidecar's code has not changed since ${base:0:9} — leaving it running"
            printf '%s\n' "${head}" >"${record}"
            return 0
        fi
        echo "==> The sidecar's code changed since ${base:0:9} — restarting it (open streams through it will retry)"
    else
        echo "==> The sidecar is not running — starting it"
    fi
    if managed_service_restart forward && _wait_for_sidecar "${old}"; then
        printf '%s\n' "${head}" >"${record}"
        return 0
    fi
    echo "==> The sidecar did not come back. 'mike service status' shows its state." >&2
    return 1
}

# The installed service serves the web UI embedded in its binary, which is compiled from
# frontend/build. This script does not rebuild that folder, so say when it predates the newest
# frontend commit: the deploy would put an older web UI live.
warn_if_web_ui_is_stale() {
    local built changed
    built="$(date -r "${PROJECT_ROOT}/frontend/build/index.html" +%s 2>/dev/null || echo 0)"
    changed="$(git -C "${PROJECT_ROOT}" log -1 --format=%ct -- frontend/src frontend/static \
        ':(exclude,glob)frontend/src/**/*.stories.*' ':(exclude,glob)frontend/src/**/*.test.*' 2>/dev/null || true)"
    if (( built < ${changed:-0} )); then
        echo "==> WARNING: frontend/build is older than the newest frontend commit, so this deploy" >&2
        echo "    carries an older web UI. Run 'make spa' and deploy again to bring it up to date." >&2
    fi
}

# Put binary $1 where the service runs it. The copy is made beside it and renamed over it, so
# the running process keeps its own inode (cp over a running binary SIGKILLs it on macOS) and
# SERVICE_BIN is never missing. 0 = replaced, 1 = nothing changed.
install_service_binary() {
    local tmp="${SERVICE_BIN}.deploy.$$"
    if cp "$1" "${tmp}" && chmod +x "${tmp}" && mv -f "${tmp}" "${SERVICE_BIN}"; then
        return 0
    fi
    rm -f "${tmp}"
    return 1
}

# Restart the proxy service and wait for a process with a new boot generation to answer, for
# SERVICE_WAIT_SECONDS. The smoke boot has already applied any migration, so a build that has
# not answered by then is broken and every extra second is outage. $1 = label. A failed restart
# command is a failure too.
restart_service_and_wait() {
    local before
    before="$(health_boot_generation "${INSPECT_ADDR}")"
    managed_service_restart proxy || {
        echo "==> Restarting ${SERVICE_ID} failed ('mike service status' shows its state)" >&2
        return 1
    }
    WAIT_MAX_SECONDS="${SERVICE_WAIT_SECONDS:-60}" wait_new_generation "${INSPECT_ADDR}" "${before}" "$1"
}

# Cutover under an installed service (see the header of deploy-proxy.sh). Always exits: 0 when
# the new build answers as a new process, 1 otherwise. Frees no port, kills no pid, starts no
# process; the supervisor does the starting.
cutover_via_service() {
    local service_log
    service_log="$(managed_service_log || true)"
    warn_if_web_ui_is_stale
    echo "==> Cutover: replacing ${SERVICE_BIN} and restarting ${SERVICE_ID}"
    if ! install_service_binary "${STAGED_BIN}"; then
        echo "==> Could not write ${SERVICE_BIN} — the service was not touched." >&2
        exit 1
    fi
    CUTOVER_DONE="true"   # the live binary is replaced; the abort notice would be wrong from here
    if restart_service_and_wait "new proxy"; then
        verify_live_build_sha "${INSPECT_ADDR}"
        # Record what is now live so the NEXT deploy's smart-skip and .prev are trustworthy.
        rm -f "${DEPLOYED_BIN}"
        cp "${STAGED_BIN}" "${DEPLOYED_BIN}"
        git -C "${PROJECT_ROOT}" rev-parse HEAD >"${DEPLOY_DIR}/mike.deployed.commit" 2>/dev/null || true
        printf '%s\n' "${BUILD_PROFILE:-release}" >"${DEPLOY_DIR}/mike.deployed.profile"
        rm -f "${PID_FILE}"   # the supervisor owns the pid; a pid file of ours would only mislead
        refresh_mike_cli || true
        sync_service_sidecar || exit 1
        echo
        echo "==> Cutover complete. The new proxy is live and healthy under ${SERVICE_ID}."
        echo "    proxy bind:   http://${MIKE_ADDR}/v1/"
        echo "    inspect bind: http://${INSPECT_ADDR}/api/"
        echo "    service log:  ${service_log}"
        echo "    'mike service status' shows both services."
        exit 0
    fi

    echo "==> The new proxy did not come up under ${SERVICE_ID} — service log: ${service_log}" >&2
    if [[ -f "${service_log}" ]]; then tail -n 30 "${service_log}" >&2 || true; fi
    if [[ -x "${PREV_BIN}" ]]; then
        echo "==> Rolling back to the previous binary (${PREV_BIN})" >&2
        echo "    NOTE: rollback is only safe if this deploy's migrations were additive." >&2
        if install_service_binary "${PREV_BIN}" && restart_service_and_wait "rolled-back proxy"; then
            rm -f "${DEPLOYED_BIN}"
            cp "${PREV_BIN}" "${DEPLOYED_BIN}"
            echo "==> Rollback succeeded — the previous binary is live under ${SERVICE_ID}." >&2
            echo "    The new build failed its health check. Service log: ${service_log}" >&2
            exit 1
        fi
        echo "==> ROLLBACK ALSO FAILED. The proxy service is DOWN; ${SERVICE_ID} keeps retrying ${SERVICE_BIN}." >&2
        echo "    Inspect the service log (${service_log}) and ${SMOKE_LOG}." >&2
        exit 1
    fi
    echo "==> No rollback binary available. The proxy service is DOWN; ${SERVICE_ID} keeps retrying ${SERVICE_BIN}." >&2
    echo "    Inspect the service log (${service_log}) and ${SMOKE_LOG}." >&2
    exit 1
}

# instance.boot_generation from an /api/health body on stdin. It changes with every process
# start, so it tells a new process from the one that was answering before. Prints nothing when
# the body does not carry one. Newlines count as whitespace, so a pretty-printed body parses.
parse_boot_generation() {
    tr '\n' ' ' \
        | grep -oE '"boot_generation"[[:space:]]*:[[:space:]]*"[^"]+"' \
        | head -n1 \
        | sed -E 's/.*:[[:space:]]*"([^"]+)"/\1/' \
        || true
}

# The boot generation the inspect API at $1 (host:port) reports, or nothing when it does not answer.
health_boot_generation() {
    local body
    body="$(curl --silent --fail --max-time 2 "http://$1/api/health" 2>/dev/null || true)"
    printf '%s' "${body}" | parse_boot_generation
}

# Wait until the inspect API at $1 answers with a boot generation that differs from $2 (empty
# when nothing was answering before), for at most WAIT_MAX_SECONDS. $3 = label for messages.
# A process id is no handle once a supervisor restarts things, and any 200 on the port could be
# the process that was already there, so a changed boot generation is the only proof here that
# the process we started is the one answering.
wait_new_generation() {
    local addr="$1" old="$2" label="$3" now deadline
    deadline=$(( SECONDS + ${WAIT_MAX_SECONDS:-300} ))
    while :; do
        now="$(health_boot_generation "${addr}")"
        if [[ -n "${now}" && "${now}" != "${old}" ]]; then
            return 0
        fi
        if (( SECONDS >= deadline )); then
            echo "==> ${label} did not answer as a new process within ${WAIT_MAX_SECONDS:-300}s" >&2
            return 1
        fi
        sleep 0.2
    done
}
