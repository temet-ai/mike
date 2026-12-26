-- #1092: the commit Wright pushed for a day's pull request. Only this commit may be merged, and only
-- once every check on it has passed. It is written when the push went through, so a restart goes on
-- from it and nothing has to be read from a local branch.
SET LOCAL lock_timeout = '2s';

ALTER TABLE wright.fix_batches ADD COLUMN IF NOT EXISTS pushed_sha text;

COMMENT ON COLUMN wright.fix_batches.pushed_sha IS
    'The commit pushed for the pull request of the day; the only one Wright merges (temet-ai/mike#1092).';
