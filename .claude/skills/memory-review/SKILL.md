---
name: memory-review
description: "Diagnose and check mike's background LLM workers, including the supply-verdict pass in memory review: which machine holds a role's lease, which machine made each recorded decision, and why verdicts or other output are missing. Use this whenever a worker or pass is producing nothing, has gone quiet, stalled or keeps failing, when no new verdicts show up, or when omit's log looks clean or empty but results never arrive. Use it before reading logs, restarting anything or blaming the code, prompt or model. Also use it to audit or answer questions, such as whether the memory review ran overnight, whether supply verdicts are being written, which machine (omit, core-ssh or another) is running a role, or how failures split across machines."
---
<!-- mike-learning-generated:v1 -->

# Memory review

This skill covers finding out why a mike background worker, such as the supply-verdict pass, produces nothing, and checking which machine is doing its work. A role is held by lease and can sit on a different machine from the one you are looking at. That machine's calls can all fail while omit's work fine, so omit's log alone can mislead.

For any question about a worker's output or health:

1. Identify the role (for the supply-verdict pass it is `supply_verdict`).
2. Read `llm.worker_leases` for that role to see which machine holds it.
3. Break the role's rows in `decisions.records` down by `machine_uuid`, and turn the ids into names with `projects.machines`.
4. Only then read logs or blame code, starting with the machine the data points to.

In the answer, name the machine that holds the lease and say what each machine recorded, so the reader can check the conclusion.

The evidence behind these rules is in [references/lessons.md](references/lessons.md).

Reference files:

- [references/supply-verdict-pass.md](references/supply-verdict-pass.md): read when the supply-verdict pass writes no verdicts, or you are checking whether it is writing them.
- [references/worker-by-machine.md](references/worker-by-machine.md): read when any other mike worker produces nothing or fails, or you are asked which machine runs a role.
