---
name: tool-component-index
description: "Find repository components and their supported props before creating another helper or UI primitive. Applies to this repository."
---
<!-- mike-learning-generated:v1 -->

Use the validated `component-index` procedure when its purpose matches the task.

Contract: Read-only component-related entries from the existing component index script, using its search mode. All frontend sources and script content participate in invalidation.

Inspect the current contract with `scripts/tool-reuse show component-index`. Run `scripts/tool-reuse run component-index`; it returns a compact receipt and paths to full stdout/stderr. Read only the result relevant to the question. Preserve the command's exit code. Use `--fresh` when current conditions are not covered by the recipe's declared dependencies.

Do not recreate this helper in a new session. If the procedure is inadequate, improve and validate the existing recipe, preserving its scope and provenance.
