# scripts/shell/cdx.zsh — `cx` and `cdx`: start OpenAI Codex through mike so its Responses
# traffic is captured, the way `cc` integrates Claude Code.
#
# `cx` adds --dangerously-bypass-approvals-and-sandbox (Codex's equivalent of cc's
# --dangerously-skip-permissions); `cdx` starts Codex with its own approval settings.
# Remove any older `alias cx=…` from ~/.zshrc: an alias wins over this function.
#
# Source it from ~/.zshrc beside cc.zsh:
#   _temet_cdx_lib="$HOME/projects/temet/temet-proxy/scripts/shell/cdx.zsh"
#   [ -r "$_temet_cdx_lib" ] && source "$_temet_cdx_lib"
#
# `cdx` points Codex's model provider at mike's /codex route on the proxy bind
# (`-c openai_base_url=http://127.0.0.1:9988/codex/pid/<Codex's pid>`). mike relays each request to the
# upstream the credentials belong to (ChatGPT login → chatgpt.com/backend-api/codex,
# API key → api.openai.com/v1), captures complete request/response content, and registers
# the Codex session on the workspace roster. mike answers Codex's Responses WebSocket
# upgrade with 426, so Codex falls back to HTTP/SSE. Repeated content shares storage.
#
# The pid lets mike's workspace reaper see that Codex has exited; after Codex returns, `cdx`
# asks for one reaper sweep (POST /api/workspace/reap) so the session leaves the roster at once.
# A proxy on another machine gets no pid: that machine cannot check this one's processes.
#
# When mike's inspect API does not answer, the launch is UNCAPTURED and says so on stderr.
# Setup removes Mike-owned hooks and prepares MCP; capture and identity use the proxy.
# Unrelated hooks and settings are preserved.
# `cx` does not clash with scripts/cx (the cargo wrapper), which is always run by its path.
# Docs: docs/CODEX_CAPTURE.md.

_temet_cdx_proxy="${MIKE_CDX_PROXY:-http://127.0.0.1:9988}"
_temet_cdx_health="${MIKE_CDX_HEALTH:-http://127.0.0.1:9989/api/health}"
_temet_cdx_inspect="${MIKE_INSPECT_URL:-${_temet_cdx_health%/api/health}}"
_temet_cdx_installer="${${(%):-%N}:A:h:h}/codex-hooks/install"

_temet_cdx_up() {
  curl -s -o /dev/null -m 2 -f "$_temet_cdx_health"
}

_temet_cdx_proxy_is_local() {
  [[ "$_temet_cdx_proxy" =~ '^https?://(127\.0\.0\.1|localhost|\[::1\])(:[0-9]+)?(/|$)' ]]
}

# The subshell execs Codex, so the pid it puts in the URL is Codex's own.
_temet_cdx_captured() {
  (
    local base="$_temet_cdx_proxy/codex"
    if _temet_cdx_proxy_is_local && zmodload zsh/system 2>/dev/null; then
      base="$base/pid/$sysparams[pid]"
    fi
    exec command codex -c "openai_base_url=\"$base\"" "$@"
  )
}

# A sweep that fails is made up by the reaper's own tick.
_temet_cdx_reap() {
  curl -s -o /dev/null -m 2 -X POST "$_temet_cdx_inspect/api/workspace/reap" >/dev/null 2>&1
}

# $1 = launcher name for messages, remaining args = codex argv.
_cdx_launch() {
  local name="$1" rc
  shift
  if [[ -x "$_temet_cdx_installer" ]]; then
    "$_temet_cdx_installer" --proxy-only --codex-home "${CODEX_HOME:-$HOME/.codex}" \
      --mike-url "$_temet_cdx_inspect" || \
      echo "$name: Mike integration setup failed; check Mike MCP configuration" >&2
  else
    echo "$name: Mike integration installer is missing; check Mike MCP configuration" >&2
  fi
  if _temet_cdx_up; then
    # `always`: a Codex killed by Ctrl-C aborts this function before any later line.
    {
      _temet_cdx_captured "$@"
      rc=$?
    } always {
      _temet_cdx_reap
    }
    return $rc
  else
    echo "$name: mike not reachable at $_temet_cdx_health — starting Codex UNCAPTURED (run ./scripts/start-proxy.sh in temet-proxy first)" >&2
    command codex "$@"
  fi
}

(( ${+aliases[cx]} )) && unalias cx
cdx() { _cdx_launch cdx "$@"; }
cx()  { _cdx_launch cx --dangerously-bypass-approvals-and-sandbox "$@"; }
