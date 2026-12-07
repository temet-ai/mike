---
name: mike-db-tests
description: "Run, write, review or debug database-backed tests in the mike crates (tests using Db::boot or acquire_ephemeral_db) through scripts/cx nextest. Use when a mike test run reports \"0 tests run\", when filtering tests by name in the mike crate, when checking whether DB tests were actually exercised in CI or a review, or when answering how to run a mike DB test, even if the user never says \"profile\"."
---
<!-- mike-learning-generated:v1 -->

# Mike db tests

Database-backed tests in the mike crates (anything calling `Db::boot()` or `acquire_ephemeral_db`) are excluded by nextest's default profile. A default run therefore matches nothing and prints "0 tests run". That looks like a pass but proves nothing, so any claim that such a test passed needs a run with the `db` profile.

Steps for any task here:
1. Decide whether the test touches the database (uses `Db::boot()` or `acquire_ephemeral_db`, or lives in a module like `wright::watch::checks_tests`).
2. If it does, run it through `scripts/cx nextest run --profile db ...`, never the default profile.
3. Check the output reports at least one test run. "0 tests run" means the filter or profile is wrong, not that the code is fine.
4. When reviewing or auditing, verify that the evidence cited for DB tests came from the `db` profile.

References:
- [references/running-db-tests.md](references/running-db-tests.md): read when you are running, filtering or debugging a mike DB test, or when a run says "0 tests run".
- [references/reviewing-db-test-results.md](references/reviewing-db-test-results.md): read when you are reviewing, auditing or answering questions about whether mike DB tests were really run or passed.
