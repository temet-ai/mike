Lessons behind the fleet-seat-liveness skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3289 rev:1] correction

When a purpose-built kit or skill exists for the task (e.g. the `fleet` kit for fleet status, stuck tasks, and why a start was refused), use it first instead of running commands by hand or reading source. If a run went slower than the kit would have allowed, work out why the kit wasn't used and fix that, rather than just noting it.

Source: lesson 3289; turn 63651; stage long_term; source judge.

## [lesson:3317 rev:1] correction

Before reporting a usage limit or login failure as blocking a machine, verify that it still holds now and which account or credential it applies to. A past refusal in a log is not current state; if logins there are working, including your own session on that machine, check and explain the contradiction before calling the machine limited.

Source: lesson 3317; turn 64870; stage long_term; source judge.

## [lesson:3340 rev:1] convention

Before saying a usage or key limit is blocking work, name the account that holds it and check that the limit still applies now. A limit belongs to one account, identified by the anthropic-organization-id or the OpenRouter key's fingerprint, never to "Claude" or a machine: one account can be exhausted while another still has capacity. Which organization id belongs to which account is recorded in mike (lesson 3340), not in this repository.

Source: lesson 3340; turn None; stage long_term; source harvester.
