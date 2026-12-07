---
paths:
  - .claude/rules/**
title: Rules index
status: active
summary: Rule groups, loading scope and maintenance.
---

# Rules

| Group | Scope | Contents |
|---|---|---|
| [Workflow and documentation](workflow-and-documentation.md) | Every session | Threads, acceptance criteria, docs and architecture |
| [Rust, database and reliability](rust-database-reliability.md) | Rust, SQL, backend tests and Cargo manifests | Rust conventions, SQL, test isolation and resilience |
| [Agent behavior and data handling](agent-behavior-and-data.md) | Proxy/MCP and data-bearing source/config | Feature defaults, inspection, system prompts and steering |
| [Frontend development and testing](frontend-development.md) | Frontend, stories and Vite artifacts | Components, copy, tests, stories and dev server |
| [Visual design and UI behavior](visual-design-and-ui.md) | UI code/docs and data-ordering sources | Tokens, accessibility, layout, lists and TUI |

## Loading and scope

`workflow-and-documentation.md` and `mike-lessons.md` are always loaded. mike generates `mike-lessons.md` in
each checkout from its accepted lessons; a fresh clone has none until mike writes it. Other groups declare
`paths:`; each section applies only to its named concern. Grouping broadens the context
loaded for a matching file, not the scope of each instruction. Keep the files top-level
for rule discovery.

Superseded files are redirects with non-matching `paths:` for immutable citations. Keep
no policy in a redirect; edit its canonical group. Do not rewrite migrations or captured
fixtures to rename a rule.

## Maintaining rules

- Keep only instructions that change a decision. Prefer direct wording and one reason;
  remove duplication, dated history, fixed SHAs, copied inventories and version snapshots.
  Preserve required budgets and contracts; refer to source for implementation values.
- Keep related requirements together. Scope exceptions explicitly and resolve contradictions
  against operator intent and current code; do not weaken a rule merely because code violates it.
- Delete unused rules; use redirects only for references that must survive.
- Use `title`, `status`, `summary` and scoped `paths` frontmatter; deliberate global rules
  omit `paths`. Redirects add `superseded_by` and `status: superseded`.
