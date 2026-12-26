---
title: What mike stores and sends
status: active
created: 2026-11-05
updated: 2026-12-26
summary: Reference list of what mike sends off the machine, what it writes and where, and how to remove it.
---

# What mike stores and sends

mike has no telemetry and no update check. Change this file in the same commit as any code
that changes what is stored or sent. [`SECURITY.md`](SECURITY.md) covers the trust boundary
and where keys live; [`CONFIGURATION.md`](CONFIGURATION.md) lists every setting named here.

## What it sends, and where

| To | What | When |
|---|---|---|
| `upstream_url` (`https://api.anthropic.com` by default) | Each request Claude Code sends to the proxy bind, with the caller's own credential header, after mike's configured rewrites | For Claude Code model traffic routed through mike |
| `https://chatgpt.com/backend-api/codex` or `https://api.openai.com/v1` by default | The routed [Codex model request](CODEX_CAPTURE.md#what-mike-does-with-it). Eligible requests can carry pending Mike mail and reminders | The ChatGPT route uses the former; the API-key or unclassified route uses the latter. Override them separately with `MIKE_RESPONSES_CHATGPT_UPSTREAM` and `MIKE_RESPONSES_OPENAI_UPSTREAM` |
| The configured PostgreSQL server | Captures and persisted application state | When persistence is enabled. With a remote database, these writes leave the machine |
| `openrouter.ai` | Captured conversation text, for the steerer, session judge, judge worker, `mike eval run` judge runs and lesson-relation detection | Only when an OpenRouter key is set and the feature is on; all are off by default |
| The configured embedding URL | Text to embed, for semantic recall | Only when `embedding.enabled` is on. A non-loopback URL is refused unless `semantic.allow_remote_embedding` is on |
| The configured reranker URL (`rerank.url`) | The search query and the top candidate passages (each cut to 600 characters), to reorder search results | Only when `rerank.enabled` is on. A non-loopback URL is refused unless `semantic.allow_remote_embedding` is on |
| The decision model's address (`local_answers.url`) | The text one question needs, such as a prompt, the end of an answer, a lesson or a commit's diff | Only when `decisions` is on. A non-loopback URL is refused unless `semantic.allow_remote_embedding` is on |
| `huggingface.co` and `github.com` | Nothing of yours: the download of the decision model and of llama.cpp | `scripts/install-decision-model` |
| The `claude` or `codex` CLI the prompt assistant starts | Prompts the operator writes there, under that CLI's own login | Only when the prompt assistant is used |
| Docker Hub, the Debian package mirror and `github.com` (the pgvector release tag) | The image pull and local build of the managed database | `mike db up`, `mike database provision` |

For optional features and their data destinations, see [What leaves your machine](user-guide/privacy.md#what-leaves-your-machine).

## What it writes, and where

| Place | What | Moved by |
|---|---|---|
| The PostgreSQL database (managed Docker volume, or the one you point mike at) | Eligible captured traffic and application state, including sessions, rules, settings, lessons and notes. See [capture limits and masking](user-guide/privacy.md#traffic-without-a-session-id). The session expiry sweep does not cover sessions with [Codex proxy captures](CODEX_CAPTURE.md#capture-and-storage) | `database_url`, the managed database's volume |
| `$XDG_CONFIG_HOME/mike/` (`~/.config/mike/`) | `config.toml` | `XDG_CONFIG_HOME`, `--config` |
| `$XDG_STATE_HOME/mike/` (`~/.local/state/mike/`) | Machine identity, the managed database's Compose files and owner-only password file, `service-token.<port>` (mode 0600) | `XDG_STATE_HOME` |
| `log_dir` / `data_dir` | The daemon's log and pid file | `MIKE_DATA_DIR`, `--data-dir` |
| The sidecar's CA folder (`~/.local/share/proxy-forward/`) | A generated CA certificate and key (key mode 0600), only when the `proxy-forward` sidecar is used | The sidecar's own setting |

## Removing it

Stop mike, then `mike db down` (or `mike database stop`). To remove all data, delete the managed database's
Docker volume and the config and state folders above. [`RECOVERY.md`](RECOVERY.md) covers
backup and restore of the same set.
