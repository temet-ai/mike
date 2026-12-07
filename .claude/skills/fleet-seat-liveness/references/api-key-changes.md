# Api key changes

Read this when an OpenRouter or local-LLM key is changed or audited, or calls fail with exhausted-key errors or 401s.

## Update every machine that uses the key

When an OpenRouter or local-LLM API key changes, update it on every machine that uses it:

- `core-ssh`
- `omit`
- `mac`
- `deus`
- `infra`

`core-ssh` is named explicitly because it belongs in the set along with the other four. A machine left with the old key keeps making failing calls, showing up as exhausted-key errors or 401s.

1. Go through the list and find where each machine holds the key.
2. Update each one that uses it.
3. Verify on each machine which key is now in use, comparing fingerprints without printing the key.
4. Report the result per machine, including any that were unreachable or not checked. Do not call the change complete while one is outstanding.

## Diagnosing failures after a change

On an exhausted-key error or a 401, first compare the fingerprint of the key that machine is using with the current one. A stale key explains the failure on that machine only; it does not show that the current key or its account is limited. Check that separately, as described in `limits-and-logins.md`.

Lessons: 3330, 3340.
