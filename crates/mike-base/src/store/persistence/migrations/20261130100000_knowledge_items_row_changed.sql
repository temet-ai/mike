-- `proxy.row_changed` (feed table `knowledge_items`) when a statement leaves a
-- memory.knowledge_items row waiting for an embedding. The knowledge sweep read
-- its pick of items to embed every 30 s on the lease holder (about 120 calls an
-- hour) while about 98% of the calls found nothing (Wright finding 60, problem
-- 72684). It now reads again only after this notice, or once the next waiting
-- row's ready_at has passed.
--
-- Every write that makes work for the sweep lands here: the watch triggers'
-- upsert (memory.track_knowledge_item), the reconcile pass, the model re-mark and
-- a failure's backoff. Rows the sweep finishes (needs_embedding = false) stay
-- silent. Statement-level with transition tables, so a reconcile that marks many
-- rows sends one notice.

CREATE OR REPLACE FUNCTION mike.notify_row_changed_knowledge_items()
RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    v_id bigint;
BEGIN
    SELECT max(n.id) INTO v_id FROM knowledge_items_new n WHERE n.needs_embedding;
    IF v_id IS NOT NULL THEN
        PERFORM pg_notify('proxy.row_changed', json_build_object(
            'table',      'knowledge_items',
            'id',         v_id::text,
            'session_id', NULL,
            'op',         TG_OP
        )::text);
    END IF;
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_knowledge_items_row_changed_insert
AFTER INSERT ON memory.knowledge_items
REFERENCING NEW TABLE AS knowledge_items_new
FOR EACH STATEMENT EXECUTE FUNCTION mike.notify_row_changed_knowledge_items();

CREATE OR REPLACE TRIGGER trg_knowledge_items_row_changed_update
AFTER UPDATE ON memory.knowledge_items
REFERENCING NEW TABLE AS knowledge_items_new
FOR EACH STATEMENT EXECUTE FUNCTION mike.notify_row_changed_knowledge_items();
