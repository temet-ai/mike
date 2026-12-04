-- no-transaction
-- An Agent dispatch pairs with its worker's instance, and a worker's requests inherit the
-- dispatching turn, by matching the dispatch's worker_producer_id to the requests'
-- claude_code_agent_id (temet-ai/mike#636, #637). Without this index each lookup walked every
-- tool use of the session (76,275 index probes for session 8a1cfd5c on 2026-12-04).
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_agent_dispatches_worker_producer_id
    ON agents.dispatches (worker_producer_id)
    WHERE worker_producer_id IS NOT NULL;
