---
name: wright
description: "Rules for the problem investigator (Wright) in temet-proxy: its problems, causes, findings, follow-ups, remedies, queue and prompts. Use this skill for any of these, even if Wright is not named: something was flagged as a problem (an observed timeout, a failed check or an error) and you wonder whether it is already known or should become an issue; finding duplicates among filed issues; grouping open problems to see what is behind them; choosing what to investigate next from the problem queue; why one cause ranks above another; which causes already have a fix, remedy or follow-up in flight; whether an issue is getting spammed with repeat comments; a claim that a database read has no freshness check or is re-read every tick; and editing or auditing the investigator's briefs, job prompts, commands or framing. Covers questions and reviews as well as changes. Prefer it over a general issue-to-merge workflow for triage and ranking. Not for adding or changing product features or settings (such as making a request timeout configurable), HTTP caching or response headers, CI workflows, or prompts unrelated to the investigator."
---
<!-- mike-learning-generated:v1 -->

# Wright

Wright is the project's problem investigator. These rules stop it, and anyone working with its output, from treating known problems as new, repeating work already in hand, adding checks that already exist, or leaving its instructions contradicting each other. They apply to doing the work, reviewing it and answering questions about it. "The investigator", "the problem queue" and "causes" refer to this.

## Core rules

- A new occurrence that matches an open problem, finding or filed issue is a repeat that raises its priority, not a new problem.
- Choose investigations by priority, not age.
- A cause that already has a finding, live follow-up or remedy is not investigated again.

Open the reference for your situation before acting or answering; it has the details these rules leave out.

## References

- [references/triage-and-causes.md](references/triage-and-causes.md): read when something was flagged, or you are looking for duplicates, grouping or ranking causes, choosing what to investigate, checking what is already in hand, or commenting repeats.
- [references/freshness-follow-ups.md](references/freshness-follow-ups.md): read when a follow-up, issue or request says a database read has no freshness check or is re-read on every tick.
- [references/instructions-and-prompts.md](references/instructions-and-prompts.md): read when changing or auditing Wright's framing, commands, briefs or job prompts.

The evidence behind these rules, with source turns, is in `references/lessons.md`.
