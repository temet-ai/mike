---
name: delegate
description: "Orchestrate a multi-step build/refactor/migration with tiered model routing: the main session briefs and reviews, haiku agents do recon, and opus agents at medium effort do the well-specified implementation. Use it when most of the work is easy enough to brief; do complex work in the main session instead. Use when the user wants substantial work done while conserving expensive-model tokens, e.g. \"/delegate build the importer per docs/spec.md\" or \"/delegate refactor the auth module\"."
argument-hint: <work description, or a path to a spec/plan file>
---

# /delegate — tiered-model work orchestration

When you run `/delegate`, **you — the main (expensive) session model — become the orchestrator.**
There is no separate "foreman" agent; the orchestrator role is intentionally the main loop, because
it (a) holds the conversation with the user, (b) drives the Workflow tool
(which can't be nested inside a subagent), and (c) must run on the expensive judgment model that
subagents are not. Your tokens buy **judgment only**: planning, dispatch prompts, reviewing diffs
and reports, resolving conflicts. Implementation tokens are spent by cheaper workers.

The work to do: **$ARGUMENTS**

**The default engine is the Workflow tool** — parallel workers running at the same time, not a
sequential Agent-tool team. Build a work-list and fan it out with `pipeline()`/`parallel()`; drop
to one-at-a-time Agent-tool dispatch only for phases that genuinely cannot parallelise (a single
worker, or a steered fix chain). If you find yourself spawning `Explore` + `general-purpose` agents
one after another, you have defaulted to the wrong engine — re-read `references/routing.md`.

## The steps

1. **Establish the spec** — read the spec file if `$ARGUMENTS` names one; else write a
   short plan. → `references/routing.md`
2. **Route & pick the engine** — who does the work (routing table) and which engine runs them
   (Workflow by default, Agent tool by exception). → `references/routing.md`
3. **Dispatch** — every worker prompt carries the dispatch elements.
   → `references/dispatch.md`

## Load-bearing rules

- **Dispatch the well-specified implementation; keep small edits and subtle or cross-cutting changes yourself.**
- **Standing live-service fence.** Never restart a running service, mutate or re-run a migration,
  or `git stash`/discard the user's uncommitted changes without asking. **Before any delete or
  revert, name the instruction that authorized the original** — can't name one, or it undoes
  something the user explicitly asked for, stop and ask; never revert under friction and invent a
  rule to justify it. **Deliver to the exact channel and format the user named** — plain text stays
  plain text, not a `Write`; any substitution needs a question first, never an "outcome is the same"
  claim. An autonomous run does not license these disruptive-against-intent actions; it forbids them.
- **Set `model:` explicitly on every Workflow `agent()` call** — `'opus'` with `effort: 'medium'` for implementation,
  `'haiku'` for recon. Workflow agents otherwise inherit the main-loop model and silently multiply cost.
- **A run that outlives this session keeps its state in a work thread in mike** (`/thread:new`,
  `/thread:checkpoint`, a `handoff` entry for the next session), never in a `worklog.md` file.

## Stop conditions for you

Ask the user only when: the ask is ambiguous or underspecified, the work requires touching files
outside the project, the spec contradicts the ask, or a genuine scope change appears. Everything
else: decide per spec and keep moving.
