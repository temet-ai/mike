# Running db tests

Read this when you are running, filtering or debugging a mike database test, or a nextest run reports "0 tests run".

Pass `--profile db` to `scripts/cx nextest run` for any test that uses `Db::boot()` or `acquire_ephemeral_db`. The default profile filters those tests out, so the run finds nothing and reports "0 tests run". The filter is not wrong; the profile is.

Command pattern for a single crate and name filter:

`scripts/cx nextest run --profile db -p mike --lib -E 'test(/x/)'`

Replace `x` with part of the test name. The same applies to tests in other mike crates; the default profile skips every DB-backed test there, including `wright::watch::checks_tests` in crates/mike.

If you see "0 tests run":
1. Re-run the same command with `--profile db` added.
2. If it is still 0, then check the `-p` crate, `--lib` versus integration target, and the `test(/.../)` regex.

Why it matters: a zero-test run exits cleanly and looks like success, so the missing profile is easy to miss. Always read the test count in the summary line.

Lessons: 3639, 3725.
