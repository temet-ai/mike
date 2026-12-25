---
name: fleet-worker
description: "Work as a worker or template seat of a Mike fleet: finish one task, commit with fleet_commit and report with fleet_report."
---

# Working in a fleet

Read the project's fleet file first when your brief names one. Your task's open obligations are notes tagged `acceptance-obligation` and `fleet:<fleet id>`.

## Working

- Change only your task's files and generated outputs. Never accept or restore peers' snapshots.
- Use existing libraries, conventions and project commands; `ask` before adding a dependency, tool or convention.
- Do not repair peers' work: send an outside failure's command and output to its owner.

## Reporting

Report with `fleet_report` when your task's work is in.

Address a received FAIL before new work, then end the turn.

## Blocked work

A `blocked: true` ask (mike's `ask`, not ask-kit's) says what you tried. End only when nothing can move; mail wakes you.
