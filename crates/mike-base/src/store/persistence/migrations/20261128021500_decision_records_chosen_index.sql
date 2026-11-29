-- no-transaction
-- The outcome labellers read decision records by point and day and keep only the applied ones; on 2026-11-27
-- change_author wrote 9,584 records and 242 of them were chosen, so its next-commit labeller read every one of the
-- rest from the heap to drop it (about 50,000 blocks a call). This index holds only chosen records.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_decision_records_chosen_point_created
    ON decisions.records (point, created_at) WHERE applied = 'chosen';
