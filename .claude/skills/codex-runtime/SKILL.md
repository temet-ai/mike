---
name: codex-runtime
description: Where mike's OpenAI Codex support lives, the facts its runtime contract fixes, and how to run the installed codex CLI and its app-server (JSON-RPC handshake, JSON schema, recorded event transcripts as fixtures, login) without touching the operator's own Codex home, login or hooks. Use before changing crates/mike-base/src/runtime/, launch/codex/, runtime/codex_observe/, Codex or Responses capture in crates/proxy-forward, scripts/codex-hooks/ or docs/RUNTIME_CONTRACT.md, and before running the `codex` command at all.
---

# Codex runtime

## Where it lives

- The contract is `docs/RUNTIME_CONTRACT.md`: namespaces, thread bindings, raw events, replay.
  Types are in `crates/mike-base/src/runtime/identity.rs` and
  `crates/mike-runtime/src/runtime/events.rs`, persistence in
  `crates/mike-runtime/src/store/persistence/runtime/` (with a `codex/` folder).
- `runtime/codex/` decodes app-server notifications into items, lifecycle and usage
  (`decode_items.rs`, `decode_lifecycle.rs`, `project.rs`, `usage.rs`, `history/`). Persistence in
  `store/persistence/runtime/codex/` calls it. Test input builders are in `runtime/codex/test_support.rs`.
- Fleets launch Codex seats: `crates/mike-fleet/src/launch/fleet/seat.rs` (`begin_codex`)
  through `launch/codex/`, and `launch/fleet/checks.rs` checks a Codex seat's model, effort and
  agent. herdr starts only `claude` (`crates/mike-launch/src/launch/herdr/open.rs`).
- `crates/mike-codex/` parses Codex hooks and telemetry.
- `services/prompt-assistant/src/codex/appServer.ts` is a working app-server client in
  TypeScript (handshake, requests and notifications). Its
  `services/prompt-assistant/src/agent/runCodexTurn.ts` returns `costUsd: 0`. That zero means
  unknown, and none of this is wired to the runtime contract. Don't copy the zero.

## Version and schema

- The facts below were recorded with Codex 0.167.1; compare that with `codex --version` before
  trusting them.
- `codex app-server generate-json-schema --out <dir>` writes the schema:
  `ClientRequest.json` lists the request methods and `ServerNotification.json` the
  notifications. Add `--experimental` to get experimental methods and fields, such as
  `experimentalRawEvents`. Use the schema for the shape of a message, not as proof that Codex
  sends it.
- Usage arrives as `thread/tokenUsage/updated` `{threadId, turnId, tokenUsage: {last, total,
  modelContextWindow}}`, and each part breaks down into `inputTokens`, `cachedInputTokens`,
  `cacheWriteInputTokens`, `outputTokens`, `reasoningOutputTokens` and `totalTokens`. Store
  `total` (cumulative) apart from `last`. Never add totals together. Missing usage is not zero.
- The hook events are the `HookEventName` enum in the generated schema. `hooks/list` reports
  configured hooks and their trust status.

## What hooks and telemetry don't show

- Hosted tools (`web_search`, `image_generation`, `file_search`, `code_interpreter`) run on
  OpenAI's side and send no hook: mike sees at most a telemetry record, never input or output.
- No hook fires for a `write_stdin` poll of a long-running command. Telemetry can give the id of the
  process session, but not the command it belongs to.
- A tool nested in a code-mode `exec` call carries no id of that call. Only thread and time link
  them, and hooks report the nested call under its own name (`Bash`).
- `codex.tool_result` carries a snippet of the output, so it is never stored as captured output.
- Hooks and telemetry share no model-call id with the wire, so they never add to completed
  model-call counts or usage.
- Hook payloads carry no timestamp; the stored time is when mike received the delivery.
- `PermissionRequest`, `PreCompact`, `PostCompact` and `Interrupt` were not in the recordings:
  their common metadata is accepted and their bodies are not read.

## Run Codex isolated

The operator's `~/.codex` holds his login, config, hooks and sessions. This checkout also has an untracked
`.codex/` with PreToolUse and Stop gate hooks and an MCP server. Codex picks up the home it is
given and the project `.codex/` of its working directory.

- The app-server speaks one JSON-RPC message per line on stdio: `initialize` (with
  `clientInfo`), then the `initialized` notification, then requests. If stdin closes, the server
  exits without answering the requests still queued.
- `initialize`, `account/read` (returns `account: null, requiresOpenaiAuth: true`) and
  `thread/start` with `ephemeral: true` work without a login. A turn needs a login.
- `codex login status` reports a ChatGPT login and `OPENAI_API_KEY` is not set.
- A recorded transcript contains the temp paths, the host name (`serverName`) and an
  `installationId`.

## Facts the contract fixes

- Provider ids (thread, turn, item, session) are opaque strings, not UUIDs. Keep whitespace.
  NUL is refused in indexed id fields and kept in the raw payload bytes.
- A turn is not one model request, and a requested model is not the model that ran.
- A native child has its own mike session and an owning seat. Parent and fork links are
  separate references that may arrive before their threads do.
