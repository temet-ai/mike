Lessons behind the memory-review skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3331 rev:1] convention

When the supply-verdict pass writes no verdicts, check llm.worker_leases (role supply_verdict) and the decisions.records rows for point supply_verdict, grouped by machine, before reading omit's log. Another machine (ha on 11-25) can hold the lease while every pass fails, and omit logs its not_leader skips only at debug.

Source: lesson 3331; turn 64908; stage long_term; source operator.

## [lesson:3333 rev:1] convention

Before blaming a mike worker for producing nothing, read `llm.worker_leases` for its role and break its `decisions.records` down by `machine_uuid` (names are in `projects.machines`). A role can sit on another machine, such as ha (the Home Assistant box), whose calls all fail while omit's work fine.

Source: lesson 3333; turn 64908; stage long_term; source operator.
