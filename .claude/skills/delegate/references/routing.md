# Routing & execution engine (Step 1 spec, Step 2 routing, Step 2b engine)

## Step 1 — Establish the spec (the route to the ASK)

- If `$ARGUMENTS` names a file, read it: that is the source of truth for *how* the work is done.
  Do not re-litigate decisions recorded in it. If the spec and the ask disagree, the ask wins and
  you surface the conflict to the user.
- If `$ARGUMENTS` is prose, write a short plan (scope/phases/done-criteria).

## Step 2 — Routing table (hard rules)

| Work | Worker | Engine |
|---|---|---|
| File inventory, "where is X", call-site enumeration, recon | `Explore` agent, `model: "haiku"` | Workflow `agent()` when ≥2 recon lanes run together; Agent tool for a lone scout |
| Implementation, tests, mechanical refactors, doc updates from a clear spec | project specialist agent if one exists (check `.claude/agents/`), else `general-purpose`, `model: "opus"`, medium effort | **Workflow** — fan out the work-list; Agent tool only for a steered fix chain |
| Web/library research | `researcher` agent if present, else `general-purpose` + WebSearch, `model: "opus"`, medium effort | Workflow when ≥2 questions; Agent tool for one |
| Plan decisions, dispatch prompts, diff review, conflict resolution | **you**, main loop | — |

The Engine column is the default; Step 2b is the full decision. When a phase has ≥2 independent
units, the answer is the Workflow tool — do not hand-dispatch them as a sequential team.

- Do not read source files into your own context beyond what reviewing requires — workers read
  code; you read their summaries.

## Step 2b — Execution engine: Workflow by default, Agent tool by exception

The routing table says **who** does the work; this section says **which engine runs them**.
**Start from the Workflow tool and justify any departure from it.** /delegate is the sanction to
call the Workflow tool (the user opted into orchestration by running this command) — use it.

**Default: the Workflow tool.** The moment a phase has ≥2 units of work whose file scopes don't
overlap, fan them out with `pipeline()`/`parallel()` so they run *at the same time*. This is the
norm for almost every implementation, recon-sweep, per-file migration, per-test-binary repair,
per-doc sync or audit phase. Per-unit `schema` returns and loop-until-dry for unknown-size discovery all come for free, and you don't hand-write N
dispatch prompts. If two units *could* run together, they *should* — under the Workflow tool.

**Exception: drop to the Agent tool only when the phase is one of these.**

| Phase shape | Why the Agent tool, not Workflow |
|---|---|
| A **single** worker (one recon scout, one fix) | Nothing to parallelise; the workflow harness is pure overhead |
| A **sequential, judgment-gated chain** where the next prompt depends on you reviewing the last result, and you expect to **steer mid-stream** (root-causing, iterative design, fix rounds) | The worker keeps its context warm across `SendMessage` rounds; `Workflow` cannot correct an `agent()` already in flight |

That's the whole exception list. "The stages feel separate," "it's cleaner as a team," or "a
2–3 unit list is small" are **not** reasons to abandon Workflow — a 3-unit fan-out still runs 3×
faster in parallel than dispatched one at a time, which is the entire point of this skill. When
in doubt, Workflow.

**Mixed jobs (most large work) are hybrid, Workflow-led:** recon/design via the Agent tool where
genuinely sequential, then the Workflow tool over the discovered work-list. The mechanical middle — which is most of the tokens — runs parallel.

Hard rules when using the Workflow tool under /delegate:

- **Set `model:` explicitly on every `agent()` call** (`'opus'` with `effort: 'medium'` for implementation,
  `'haiku'` for recon). Workflow agents otherwise inherit the main-loop model — on a
  Fable session that silently multiplies the cost this skill exists to avoid.
- Every `agent()` prompt carries the same six dispatch elements as Step 3 (spec excerpt,
  allowlist, read/write, stop conditions, return contract, duration). The engine changes; the
  discipline doesn't.
- Workers that must write near each other get `isolation: 'worktree'` on the `agent()` call.
