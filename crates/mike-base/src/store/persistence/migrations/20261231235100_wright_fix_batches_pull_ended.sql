-- #1092: when Wright stopped following a refused or failed batch, because its pull request was
-- closed without a merge or its branch was deleted before one was open. Until then Wright looks at
-- the batch again every ten minutes; afterwards never.
SET LOCAL lock_timeout = '2s';

ALTER TABLE wright.fix_batches ADD COLUMN IF NOT EXISTS pull_ended_at timestamptz;

COMMENT ON COLUMN wright.fix_batches.pull_ended_at IS
    'When the pull request of a batch that was not merged ended; Wright follows it no more (temet-ai/mike#1092).';
