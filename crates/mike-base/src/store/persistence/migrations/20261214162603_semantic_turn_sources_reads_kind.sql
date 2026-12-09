-- #626 change B: the semantic worker's wake (`proxy.row_changed`, feed table
-- `semantic_turn_sources`) reads the session's kind instead of memory.turn_facts.session_class,
-- so change C (#721) can drop the column. A genuine turn wakes the worker when its session's kind
-- maps to the operator class (interactive or unknown); the turn_facts triggers no longer name
-- session_class. A session with genuine turn facts whose kind later becomes an operator kind wakes
-- it through trg_sessions_semantic_turn_sources_kind (next migration), which shares this function;
-- a session with no genuine facts yet (first sight) sends nothing.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION mike.notify_row_changed_semantic_turn_sources()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_TABLE_NAME = 'turn_facts' THEN
        IF NOT EXISTS (SELECT 1 FROM sessions.sessions s
                        WHERE s.id = NEW.session_id
                          AND sessions.session_class_of(s.kind) = 'operator') THEN
            RETURN NULL;
        END IF;
    ELSIF TG_TABLE_NAME = 'sessions' THEN
        IF NOT EXISTS (SELECT 1 FROM memory.turn_facts f
                        WHERE f.session_id = NEW.id AND f.prompt_kind = 'genuine') THEN
            RETURN NULL;
        END IF;
    END IF;
    PERFORM pg_notify('proxy.row_changed', json_build_object(
        'table',      'semantic_turn_sources',
        'id',         'memory.turn_facts',
        'session_id', NULL,
        'op',         TG_OP
    )::text);
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_turn_facts_semantic_turn_sources_inserted
AFTER INSERT ON memory.turn_facts
FOR EACH ROW
WHEN (NEW.prompt_kind = 'genuine')
EXECUTE FUNCTION mike.notify_row_changed_semantic_turn_sources();

CREATE OR REPLACE TRIGGER trg_turn_facts_semantic_turn_sources_reclassified
AFTER UPDATE OF prompt_kind ON memory.turn_facts
FOR EACH ROW
WHEN (NEW.prompt_kind = 'genuine' AND OLD.prompt_kind IS DISTINCT FROM NEW.prompt_kind)
EXECUTE FUNCTION mike.notify_row_changed_semantic_turn_sources();
