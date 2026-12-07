---
name: fleet-seat-liveness
description: "Check whether fleet machines, agent seats and model accounts can take work now and why one cannot, and roll out model API keys. Load for fleet status, stuck, silent or refused work; any question or claim about a usage limit, running out of capacity or credit, or a login failure, including 'is that still true?', 'which machine?', 'is the personal account or the work one out of capacity?' and checking your own earlier report; 401 or exhausted-key errors on model calls on any machine (infra, core-ssh, omit, mac, deus), even if asked only to sort it out; and any change or audit of an OpenRouter or local-LLM API key, such as 'put the new key in place everywhere'. Also for why nothing is running on a box, why a status check was slow, or whether a fleet kit exists. Not for writing or starting a fleet, mike's background LLM workers, or Cloudflare tokens and Access logins."
---
<!-- mike-learning-generated:v1 -->

# Fleet seat liveness

This skill covers finding out whether a fleet machine or seat can work now: fleet status, stuck tasks, refused starts, usage limits, logins and the API keys behind them. It matters because a hand-run investigation is slower than the tool built for it, and an old log line or an unnamed "limit" sends the user after the wrong machine or account.

For every task in this area:

1. Look for a purpose-built kit or skill first, starting with the `fleet` kit, before running commands by hand or reading source.
2. Separate what was observed now from what a log recorded earlier. A past refusal is not current state.
3. Attribute any limit or login failure to a specific account or key, not to "Claude" or to a machine.
4. In the report, say what you checked, when it was true, which machine you checked it from and which account it applies to. Say so plainly if something is unverified.

The evidence behind these rules is in [references/lessons.md](references/lessons.md).

Reference files:

- [references/status-with-fleet-kit.md](references/status-with-fleet-kit.md): read when you are checking fleet status, a stuck task or a refused start, or a check ran slower than it should have.
- [references/limits-and-logins.md](references/limits-and-logins.md): read when you see, are asked about, or are about to report a usage limit, key limit or login failure.
- [references/api-key-changes.md](references/api-key-changes.md): read when an OpenRouter or local-LLM key is changed or audited, or calls fail with exhausted-key errors or 401s.
