---
paths:
  - "frontend/**"
  - "docs/frontend/**"
  - "**/*.stories.svelte"
  - "**/vite.config.*"
  - "**/__snapshots__/**"
  - "**/__screenshots__/**"
title: Frontend development and testing
status: active
summary: Reuse components, keep page copy concise and use canonical stories.
---

# Frontend development and testing

## Components and pages

- Reuse the listed component instead of a raw control. A missing pattern becomes a `ui/` primitive
  with its story; extract repeated markup before adding a second copy.
- Route `<style>` blocks contain layout only, not control typography or frames. Compose
  settings with `SettingsPage`, `SettingsSection` and `SettingRow`.
- Follow the guide's Voice section: a lede is one or two sentences; a setting description
  is one sentence, at most thirty words. Do not restate visible labels or badges; put
  detail in `HelpHint`, `Tooltip` or help pages.
## Tests and stories

- Fix compiler warnings; use a local `svelte-ignore` with a reason
  only when the flagged code is correct.
- Extend existing tests and shared fixtures under `src/lib/test-support/` / `__fixtures__/`.
  Use mocked modules, not
  `vi.importActual('$lib/api')`; keep Vitest mocks out of story-safe barrels.
- Give each component one working canonical story with real props and an interactive
  `play()` where applicable. Compose compound primitives in one story. Foundations
  galleries are exempt; additional variants require an operator request naming them.
  Do not collapse existing extra stories without that request.

## Development server

- Keep non-imported stories, snapshots, screenshots and test artifacts in
  `frontend/vite.config.ts`'s `server.watch.ignored`; add new artifact globs with their
  producers. Narrow an ignore only when the app imports that kind of file.
- Fix broken hot reload at the module causing it, not by ignoring application source.
- Visual and interaction constraints are in `visual-design-and-ui.md`; inspection content
  follows `agent-behavior-and-data.md`.
