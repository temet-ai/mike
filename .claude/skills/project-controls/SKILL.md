---
name: project-controls
description: "Rules for temet-proxy project controls: fleet task commits and fleet_report, the daily morning report, and planning milestones and issues so a new state, component or design in the temet-proxy code is fully integrated. Use when fleet_report refuses or rejects a sha (including a sha older than the task's last commit), when a fleet task was judged FAIL, when committing, splitting or amending a fleet task's work, when writing, scheduling or checking the morning report (what it contains, when it is due, whether fixing may delay it), or when writing or reviewing milestones and issues for a new state, component or code design and whether each issue names the existing code that must use it. Not for fleet machine or account liveness, nor for website, page or visual design milestones."
---
<!-- mike-learning-generated:v1 -->

# Project controls

This skill covers three project controls in temet-proxy that the operator has corrected before: how fleet tasks are committed and judged, how the morning report is written and delivered, and how milestones and issues are planned so new work is actually integrated. Getting these wrong wastes a fleet run, leaves the operator with a list of waiting items, or produces a plan that builds parts without achieving the goal.

Steps every task in this area takes:

1. Identify which control the request touches (fleet task commit/report, morning report, milestone/issue planning). Reviews, audits and questions about these count as much as doing the work.
2. Open the matching reference below before acting or answering, and check the work against its rules.
3. Restate the operator's actual goal in their own words (for example "live, idle or ended", or "each machine's build and what it can run") and check that the output serves it, not a set of loosely related parts.
4. When reviewing, report concrete violations (which commit, which issue, which missing section) rather than general advice.

Reference files:

- [references/fleet-task-commits.md](references/fleet-task-commits.md): read when you are committing, splitting, judging or reporting a fleet task with fleet_report, or when fleet_report refuses a sha.
- [references/morning-report.md](references/morning-report.md): read when you are writing, scheduling, reviewing or explaining the morning report.
- [references/milestone-planning.md](references/milestone-planning.md): read when you are planning or reviewing milestones and issues for a new state, component or design.
