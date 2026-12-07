-- no-transaction
-- #632: the boot load reads the held blocks of sessions with a block seen in the last 24 hours.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_injected_blocks_seen_at
    ON requests.injected_blocks (seen_at);
