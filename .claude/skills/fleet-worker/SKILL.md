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

Report with `fleet_report` when your task's work is in, giving:

- `exercised` {command, exit, output_ref}: the command that exercises the changed behaviour, word for word as you ran it in Bash, with the proof at the end of its output, or a fleet_check cited in `output_ref` as `receipt <id>`;
- `tests_changed`: every test, assertion, fixture or baseline you changed, or `"none"`;
- `unestablished`: what you could not establish, with its obligation; `[]` when nothing.

Address a received FAIL before new work, then end the turn.

## Blocked work

A `blocked: true` ask (mike's `ask`, not ask-kit's) says what you tried. End only when nothing can move; mail wakes you.
