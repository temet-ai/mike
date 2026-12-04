-- `proxy.row_changed` (feed table `semantic_embedders`) after every statement that
-- inserts, updates or deletes memory.semantic_embedders rows. The current embedder
-- row was read on every semantic worker tick and on every neighbour retrieval
-- (dossier sections, turn guard relapse evidence, lesson proposer) while the row
-- changes about once a day (Wright finding 78, problem 74883). Readers now keep the
-- row in a feed-bound memo and read it again only after this notice, which also
-- reaches processes other than the writer, such as `mike semantic check`.

CREATE OR REPLACE FUNCTION mike.notify_row_changed_semantic_embedders()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('proxy.row_changed', json_build_object(
        'table',      'semantic_embedders',
        'id',         '0',
        'session_id', NULL,
        'op',         TG_OP
    )::text);
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_semantic_embedders_row_changed
AFTER INSERT OR UPDATE OR DELETE ON memory.semantic_embedders
FOR EACH STATEMENT EXECUTE FUNCTION mike.notify_row_changed_semantic_embedders();
