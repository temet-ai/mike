-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_turn_facts_finish_check
    ON memory.turn_facts (operator_turn_id) INCLUDE (finish_check) WHERE finish_check IS NOT NULL;
