---
name: tool-script-inventory
description: "List existing repository scripts before implementing another ad-hoc tool. Applies to this repository."
---
<!-- mike-learning-generated:v1 -->

Use the validated `script-inventory` procedure when its purpose matches the task.

Contract: Read-only live script filename inventory; TTL is zero because ignore configuration and generated directory state can change. Does not authorize executing listed scripts.

Inspect the current contract with `scripts/tool-reuse show script-inventory`. Run `scripts/tool-reuse run script-inventory`; it returns a compact receipt and paths to full stdout/stderr. Read only the result relevant to the question. Preserve the command's exit code. Use `--fresh` when current conditions are not covered by the recipe's declared dependencies.

Do not recreate this helper in a new session. If the procedure is inadequate, improve and validate the existing recipe, preserving its scope and provenance.
