# Reviewing db test results

Read this when you are reviewing, auditing or answering questions about whether mike DB tests were actually run or passed.

When someone reports that mike tests passed, check how they were run.

- A run without `--profile db` does not execute DB-backed tests (`Db::boot()`, `acquire_ephemeral_db`). A pass or "0 tests run" from the default profile is no evidence for them.
- Ask for, or re-run, `scripts/cx nextest run --profile db -p mike --lib -E 'test(/x/)'` with the relevant filter and confirm the count is above zero.
- When asked how to run a particular mike DB test, give the full command with `--profile db`, not just the bare nextest form.
- When reviewing a change that adds a DB test, confirm the author ran it with the db profile, since the default profile silently skips it and a broken test would go unnoticed.

Lessons: 3639, 3725.
