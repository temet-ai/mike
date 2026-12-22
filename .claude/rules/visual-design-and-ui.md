---
paths:
  - "frontend/**"
  - "docs/frontend/**"
  - "**/*.svelte"
  - "**/*.css"
  - "**/*.ts"
  - "**/*.rs"
  - "**/*.sql"
  - "crates/mike-setup/src/tui/**"
title: Visual design and UI behavior
status: active
summary: Follow the visual sources, preserve layout and list stability, and use consistent screen vocabulary.
---

# Visual design and UI behavior

## Design sources and tokens

- Before SPA visual work, read Storybook's Foundations stories in
  `frontend/src/lib/components/__foundations__/`.
- Foundations and `frontend/src/app.css` define the implemented design.
  `docs/frontend/STYLE_GUIDE.html` is a reference export, readable as
  `docs/frontend/style-guide/guide.txt`; Foundations wins disagreements.
- Use the guide's colours, faces, edges and spacing. Uncovered choices go to the operator
  or `ui-designer`. Agent-facing guidance cites token names, not copied colour values;
  mark deliberate counterexamples `palette-example`.
- Change the `:root` FUNK palette, `[data-design='funk']` palette and export's Forge palette
  together. Font stacks use faces imported in `frontend/src/routes/+layout.svelte`, except
  platform stacks; add a face's import with its use.
- Hand-edit the export only for approved token/face changes. Preserve approved palette
  values when re-exporting. TUI visuals follow `docs/tui/STYLE_GUIDE.md`.

## Legibility and accessibility

- Judge colour legibility in the running app. Do not add WCAG/APCA contrast gates, per-token
  ratio assertions, ratio-based design changes or contrast-conformance requirements to
  agents or skills. Explain what looks wrong in the rendered context.
- Preserve structural accessibility: roles, names, labels, keyboard reach, visible focus
  and no nested interactive elements.

## Stable layout and lists

- Hover, focus, selection and status changes repaint without reflow. Do not change in-flow
  dimensions, border widths, spacing or font weights, or swap content into unsized slots.
  Reserve space with fixed slots, transparent borders, visibility or absolute positioning.
  User-opened disclosures may expand.
- Passive polling/streaming updates repaint existing rows without inserting, removing or
  reordering them, resetting scroll or reflowing the screen. Membership/order changes follow
  user action; a live-status filter is an explicit per-surface exception.
- Sort on immutable keys with stable tie-breakers, never heartbeat, streaming status or
  `last_seen`. Session grouping uses `groupByProject` and `compareByFirstSeenDesc` in
  `frontend/src/lib/grouping.ts`.

## TUI

- Use one word for each status meaning within a screen; keep distinct meanings distinct.
  Keep glyph placement and casing consistent across panels.
- Render row status as a glyph plus text, not a pill or badge. The `StatusBar` mode badge
  is the exception. Each screen may define and test its own row/column alignment.

## Checking visual work

Every visual change is checked in the running app before the operator sees it: screenshots of the changed screens are read, a separate reviewer judges them against the ask until it passes, and only then is the work shown to the operator. When the user-level `frontend-review` skill (~/.claude/skills/frontend-review), `look` and the `frontend-reviewer` agent are installed, use them for this, in that order. A push of page code is refused without the reviewer's stamp where that gate is installed.
