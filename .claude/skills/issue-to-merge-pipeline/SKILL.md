---
name: issue-to-merge-pipeline
description: "Use for the automated issue-to-merge \"software factory\": which open issue gets worked next, how the backlog is ordered and what is skipped, split or held, getting open issues planned and plan-reviewed ahead of implementation, locked worktrees for a plan, review or implementation stage, and what the pipeline is waiting on the operator for (morning report). Use to build, run, review, audit or ask about it: why issues were skipped overnight, whether the factory needs me for anything, \"do the same for all issues that don't have it\". Also use for any question about repeats in requests.injected_blocks: why injected_blocks shows many or repeated protocol or briefing blocks, whether repeated blocks are restarts, injector misfires or resumed or forked sessions, and repeat_of_request_id checks on request data. Even if nobody says \"pipeline\" or \"factory\". Not for Wright's problem queue, deploys or standup notes."
---
<!-- mike-learning-generated:v1 -->

# Issue to merge pipeline

This skill covers the continuously running issue-to-merge pipeline (work thread: software-factory). It covers how issues are chosen, planned, plan-reviewed and merged without the operator as bottleneck, and how to read the request data that shows what the pipeline did. It matters because the factory only helps if it runs ahead of the operator, reuses existing mechanisms and does not misread its own telemetry.

Steps every task here takes:
1. Identify the stage involved: selection and ordering, plan and plan-review, worktrees, operator touchpoints, or request telemetry (injected_blocks).
2. Check existing mechanisms first (the `mike-check`/`mike-gate` locked worktrees) before proposing anything new.
3. For "do the same for all issues that don't have it", enumerate every open issue lacking the thing and act on all of them, not just the next in the queue. A bare instruction like this inside a factory conversation refers to the stage just discussed.
4. Send anything needing the operator to the single morning-report list instead of pausing.
5. For reviews and audits, report concrete evidence (queries, counts, dates, the skip reason applied), not impressions.

References:
- [references/issue-selection-and-flow.md](references/issue-selection-and-flow.md): read when deciding which issue is worked next, auditing the queue or overnight skips, or checking what the pipeline is waiting on the operator for.
- [references/planning-ahead-and-worktrees.md](references/planning-ahead-and-worktrees.md): read when adding or backfilling plan or plan-review stages, applying something to all issues lacking it, or needing a locked worktree for any stage.
- [references/injected-blocks-repeats.md](references/injected-blocks-repeats.md): read when asked why `requests.injected_blocks` shows repeats.
- [references/lessons.md](references/lessons.md): the evidence behind each rule, with source turns.
