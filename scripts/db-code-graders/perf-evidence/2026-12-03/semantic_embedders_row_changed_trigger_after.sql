-- The write the new statement-level trigger trg_semantic_embedders_row_changed
-- fires on: touch_semantic_embedder (embedders.rs), with the current embedder's
-- real id. EXPLAIN cannot take the CREATE FUNCTION / CREATE TRIGGER DDL itself;
-- the trigger adds one pg_notify per statement to this write.
UPDATE memory.semantic_embedders
   SET last_checked_at = now(),
       urls_seen = CASE WHEN 'http://127.0.0.1:11434' = ANY(urls_seen) THEN urls_seen
                        ELSE array_append(urls_seen, 'http://127.0.0.1:11434') END
 WHERE id = (SELECT id FROM memory.semantic_embedders WHERE status = 'current')
