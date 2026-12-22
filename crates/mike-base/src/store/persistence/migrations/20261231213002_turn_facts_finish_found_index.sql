-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_turn_facts_finish_found
    ON memory.turn_facts (operator_turn_id) WHERE finish_check = 'found';
