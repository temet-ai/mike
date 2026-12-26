# scripts/shell/cdx.zsh — `cx` and `cdx`: start OpenAI Codex and say so when mike won't see it.
#
# `cx` adds --dangerously-bypass-approvals-and-sandbox (Codex's equivalent of cc's
# --dangerously-skip-permissions); `cdx` is plain `codex`.
# Remove any older `alias cx=…` from ~/.zshrc: an alias wins over this function.
#
# Source it from ~/.zshrc beside cc.zsh:
#   _temet_cdx_lib="$HOME/projects/temet/temet-proxy/scripts/shell/cdx.zsh"
#   [ -r "$_temet_cdx_lib" ] && source "$_temet_cdx_lib"
#
# Every Codex session reaches mike through one setting in Codex's config.toml:
#   openai_base_url = "http://127.0.0.1:9987/codex"
# :9987 is mike's sidecar. It passes Codex's requests to mike, and to OpenAI while mike is down.
# When the setting is missing, these functions ask scripts/codex-hooks/install to write it; when
# it still isn't there, the launch is UNCAPTURED and says so on stderr.
# `cx` does not clash with scripts/cx (the cargo wrapper), which is always run by its path.
# Docs: docs/CODEX_CAPTURE.md.

_temet_cdx_installer="${${(%):-%N}:A:h:h}/codex-hooks/install"

# Only the lines above the first table: a profile's own setting doesn't route other sessions.
_temet_cdx_routed() {
  local config="${CODEX_HOME:-$HOME/.codex}/config.toml"
  [[ -r "$config" ]] && sed '/^[[:space:]]*\[/,$d' "$config" | grep -Eq \
    "^[[:space:]]*openai_base_url[[:space:]]*=[[:space:]]*[\"']http://(127\.0\.0\.1|localhost|\[::1\])(:[0-9]+)?/codex[/\"']"
}

# $1 = launcher name for messages, remaining args = codex argv.
_cdx_launch() {
  local name="$1"
  shift
  if ! _temet_cdx_routed; then
    [[ -x "$_temet_cdx_installer" ]] && "$_temet_cdx_installer" --proxy-only --route --unless-off \
      --codex-home "${CODEX_HOME:-$HOME/.codex}" --mike-url "${MIKE_INSPECT_URL:-http://127.0.0.1:9989}"
    _temet_cdx_routed || \
      echo "$name: Codex's config.toml does not send it through mike — starting Codex UNCAPTURED (run ./scripts/start-proxy.sh in temet-proxy first)" >&2
  fi
  command codex "$@"
}

(( ${+aliases[cx]} )) && unalias cx
cdx() { _cdx_launch cdx "$@"; }
cx()  { _cdx_launch cx --dangerously-bypass-approvals-and-sandbox "$@"; }
