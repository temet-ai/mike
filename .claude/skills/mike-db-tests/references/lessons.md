Lessons behind the mike-db-tests skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3639 rev:1] convention

To run a mike database test (one that uses `Db::boot()` or `acquire_ephemeral_db`), pass `--profile db` to `scripts/cx nextest run`. The default nextest profile filters those tests out and reports "0 tests run".

Source: lesson 3639; turn None; stage long_term; source harvester.

## [lesson:3725 rev:1] convention

nextest's default profile skips every DB-backed test in the mike crates (including crates/mike wright::watch::checks_tests), so `scripts/cx nextest run -p mike -E 'test(/x/)'` runs 0 tests. Run them with `scripts/cx nextest run --profile db -p mike --lib -E 'test(/x/)'`.

Source: lesson 3725; turn None; stage long_term; source harvester.
