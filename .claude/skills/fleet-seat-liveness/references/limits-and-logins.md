# Limits and logins

Read this when you see, are asked about, or are about to report a usage limit, key limit or login failure.

## Verify that it still holds

Before reporting a usage limit or login failure as blocking anything:

1. Note where the claim came from and when. A refusal found in a log shows what was true then, not now.
2. Check the present state on the machine concerned.
3. If logins there are working, including your own session on that machine, you have a contradiction. Explain it before calling the machine limited. A working session on a supposedly limited machine may mean the refusal is old, or that it belongs to a different account or credential; find out which.
4. If you cannot verify it, report it as a past refusal with its time, not as a current block.

## Name the account that holds the limit

A limit belongs to one account, never to "Claude" or to a machine. One account can be exhausted while another still has capacity, so an unattributed "we hit the limit" can stop work that could have run.

Identify the account by:

- Anthropic: the `anthropic-organization-id`. Which id belongs to which account is recorded in mike (lesson 3340), not in this repository.
- OpenRouter: the key's fingerprint. Report the fingerprint, not the key itself.

If an id matches no known account, give the id and say the account is unknown instead of guessing.

## Report

State the account, the credential, the machine or machines where you saw it, whether it applies now, and when you checked. For example: "The account with organization id starting `<prefix>` refused on `<machine>` at `<time>`; checked again at `<time>`, it still refuses / now works."

When the user asks which machine a limit is on, answer with the account first, then the machines currently using that account's credential, as far as you have checked them.

Lessons: 3317, 3340.
