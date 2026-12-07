---
title: Workflow and documentation
status: active
always_loaded: deliberate
summary: Maintain work threads and acceptance criteria, and keep documentation and architecture aligned.
---

# Workflow and documentation

## Work threads

- Store multi-session work in mike's per-project work threads, not
  `artifacts/threads/*/worklog.md`. Use `work_thread_list` / `work_thread_get` and
  `work_thread_checkpoint` / `work_thread_add_entry`; use tether's tools when its mod is
  active. `/thread` is tether's interface; the mike thread mod uses `/thread:*`.
- On resuming, read the thread. Mark completed work `done`.
- A checkpoint replaces the current state: tldr, progress, next steps, blockers, questions,
  decisions and files. Keep the tldr within the tool's limit; use `brief` or `handoff`
  entries for the next session.

## Acceptance criteria

- Describe an observable end state, not an instruction or a diff. For UI work, include
  reachability through navigation, shared primitives, fit beside neighbouring content and
  live evidence for added branches. An isolated Storybook pass does not prove page fit.
- Judge criteria against the operator's intent. Passing the wording classifier in
  `crates/mike-features/src/steerer/criteria_contract.rs` does not establish product fit.

## Documentation and architecture

- Non-trivial docs and artifacts carry `title`, `status`, `created`, `updated` and `summary`
  frontmatter. Status is `draft`, `active`, `superseded` or `done`; replacement documents link
  with `supersedes` / `superseded_by`. Rule-file metadata follows this directory's README.
- Update `docs/ARCHITECTURE.md` in the same commit as changes to pipeline stages, schemas,
  workers, processes, listeners or external services.
