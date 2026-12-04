-- no-transaction
-- The daily embedding-drift sums (drift_turn_sums.sql, drift_correction_sums.sql) read one embedder's items of one
-- kind in a 35-day effective_at window. The only (kind, embedder_key) index ends in recorded_at, so each call fetched
-- every item of the embedder from the heap, vector included, and the correction sum read about 105,000 blocks a call
-- (slow_queries, 2026-12-02). This index bounds the read to the window.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_semantic_items_kind_key_effective
    ON memory.semantic_items (kind, embedder_key, effective_at);
