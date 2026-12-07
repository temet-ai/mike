# Planning ahead and worktrees

Read this when you are adding or backfilling plan and plan-review stages, applying a change to all issues that lack it, or need a locked worktree for a plan, review or implementation stage.

Plan and plan-review open issues ahead of implementation so the work runs ahead of the implementer. Adding a plan-review stage to an issue's flow is not enough: it is done only when planning and review are actually running for open issues that have not started implementing, without waiting for each to be picked up.

When told "do the same for all issues that do not have it", list every open issue lacking a plan or plan-review, start them all, and report the list with each one's state. Do not stop after the next issue in the queue; the point is to get ahead of the queue.

When the pipeline needs a locked worktree (for a plan, a review stage or implementation isolation), generalise the existing `mike-check`/`mike-gate` locked worktrees instead of inventing a new mechanism. Reuse keeps one locking behaviour to reason about and avoids divergent cleanup rules. Read how those two are created and locked before designing anything, and answer "how should we do it" by describing the generalisation of them.

Lessons: 3765, 3372.
