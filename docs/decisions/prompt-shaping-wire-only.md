---
title: Prompt shaping — what only works on the wire request
status: active
created: 2026-10-28
updated: 2026-12-26
summary: For each filter kind, lazy section, reminder and composition, what only works on the wire request and why, with source lines. mike offers tether no route for them.
---

# Prompt shaping — what only works on the wire request

Paths are under `crates/mike/src/` as they were on 2026-10-28, the date of this decision; most of
these files are in `crates/mike-features/src/` now.

tether#3 asked which of mike's filter rules, lazy sections and compositions a client that only sees
Claude Code hooks can reproduce. The answer is one kind, `inject_reminder`, and only without its
trigger, so mike keeps them all: the filter stage, the lazy-section stage and the composer run for
every session, with tether or without. The route that handed the rules to tether
(`GET /api/sessions/{id}/prompt-shaping`) and its toggle `client_serves_prompt_shaping` had no caller
and were removed on 2026-12-26 (temet-ai/mike#1082).

## Four things only the wire request shows

1. **Global cache-prefix protection.** The system array carries cache-scope markers.
   `cache_scope::last_global_index` (`cache_scope.rs:11-13`) returns the last globally scoped
   block. The filter walks `system` with `protect_global_prefix = true`
   (`filter/content_blocks.rs:36-37`) and `walk_blocks` copies every block at or before that
   index untouched (`filter/block_walk.rs:18-26`). Lazy sections apply the same boundary when
   stripping (`lazy_sections/mod.rs:141-145`). The marker exists only in the request bytes;
   a rewrite there would change a prefix Anthropic caches globally.
   `verify_global_prefix_preserved` (`cache_scope.rs:27-33`) checks it.
2. **First-request rewrite and replay.** The filter rewrites `system` only on a session's
   first primary request (`TurnOrigin::PrimaryFirst`, `filter/stage/mod.rs:239-240`;
   `apply_fresh` `:17-53`). It captures what it did with `SystemReplay::capture`
   (`:173-188`, `filter/replay/mod.rs:114`). Every later request splices the captured rewrite
   (`apply_replay`, `filter/stage/mod.rs:55-93`; `SystemReplay::apply`,
   `filter/replay/mod.rs:146`) even when the rule set has since changed (`:60-64`, log at
   `:190-196`), so the system prefix stays byte-identical for the prompt cache. After a
   restart `recover` rebuilds the capture (`:97-123`). A hook cannot do this: it needs the
   exact bytes sent last time and the comparison against this request's `system[]`
   (`:65-73`, decline `filter_replay_system_mismatch`).
3. **Thinking-block guard.** `apply_lazy_sections` returns `Unchanged` when any message holds a
   `thinking` or `redacted_thinking` block (`lazy_sections/mod.rs:108-113`, detector
   `:190-207`). Anthropic signs thinking blocks over the conversation before them, so
   rewriting `system` or inserting text into history invalidates them. The guard covers
   `inject_reminder` too, because both kinds go through `apply_lazy_sections`
   (`:23-34`). Only the message array in the wire request shows whether a thinking block is
   present.
4. **Matching inside `tool_result` and message history.** `apply_request_filter` walks the
   `content` array of every message with protection off (`filter/content_blocks.rs:41-50`).
   `walk_blocks` only transforms blocks where `is_text_block` is true
   (`filter/block_walk.rs:27-30`, `filter/content_blocks.rs:121-127`), so matching covers
   text blocks of every past user and assistant turn. Claude Code's hooks report the current
   prompt and tool calls, not the stored history that is resent each turn.

## Per kind

| Kind | Wire-only because | Source |
|---|---|---|
| `text_substring` | Case-insensitive match and slice rewrite of any `system` text block outside the global prefix and of every message text block (`MatchSpan::Slice` drop, replace, append). Needs the block text as sent, the global boundary (1), the replay (2) and history (4). | `filter/block_walk.rs:86-96`, `:123-133`; `filter/matcher.rs:8-16` |
| `xml_tag` | Whole-block match (`MatchSpan::Whole`) on a tag in `system` or history text blocks; same four constraints. A block that becomes empty is dropped (`:137-139`). | `filter/block_walk.rs:87`, `:108-122`, `:137-139`; `filter/matcher.rs:9` |
| `lazy_section` | Strips a heading's span from a non-global `system` text block, replaces it with a stub, and injects the section after a trigger. Needs the system text with headings (`find_heading_span`), the global boundary (1) and the thinking guard (3). A client that injects without stripping sends the text twice. | `lazy_sections/mod.rs:62-67`, `:139-172`, `:108-113` |
| `inject_reminder` | Appends a wrapped `text` block to the first user message after the latest assistant message whose text contains `trigger_token`. The trigger is read from message history, and the guard (3) applies. The text is never matched against the system prompt. | `lazy_sections/mod.rs:68`, `:73-88`, `:174-179`; `lazy_sections/injector.rs:3-41` |
| composition | Selected by the SHA-256 of the system prompt as Claude Code sent it: the hash is parsed from the pre-filter body (`compose_prompt/mod.rs:90-99`; `classify_and_compose` gets both bodies, `compose_prompt/stage.rs:56-66`), so a filter rewrite does not change which composition matches. `observe` passes through (`compose_prompt/decision.rs:104-106`), `template` rewrites (`:107-110`), `replace` is not enabled in V1 and falls back to passthrough as `replace_unsupported` (`compose_prompt/mod.rs:193-200`). The prompt bytes, and the global-prefix rule for template splices, exist only in the request. | as cited |

## Revisit when

Claude Code's hooks report system sections and message text as rewritable.
