# Status with fleet kit

Read this when you are checking fleet status, a stuck task or a refused start, or a check ran slower than it should have.

## Use the kit first

When a purpose-built kit or skill exists for the task, use it before running commands by hand or reading source. For fleet status, stuck tasks and why a start was refused, that is the `fleet` kit.

1. Check the available skills and kits for `fleet` before the first manual command.
2. Use it to answer the question.
3. Fall back to manual commands or source reading only for what the kit does not cover, and say which part that was.

The kit exists so that these questions are answered quickly. Rebuilding the answer by hand costs time the user notices, and may miss what the kit already knows to look at. If the user asks whether there is a fleet kit, treat it as a sign that it should already have been in use.

## When a run was slower than it needed to be

If a run went slower than the kit would have allowed:

1. Work out why the kit was not used. For example, check whether it was not discovered, its description did not match the request, it was not available on that machine, or it was skipped. These are possibilities to test, not known causes.
2. Fix that cause.
3. Tell the user the cause and the fix.

Noting the slowness alone leaves the next session to repeat it.

## Refused starts that cite a limit or login

A refusal reason is a record of what happened at that moment. Before passing it on as the current blocker, verify it as described in `limits-and-logins.md`.

Lessons: 3289, 3317.
