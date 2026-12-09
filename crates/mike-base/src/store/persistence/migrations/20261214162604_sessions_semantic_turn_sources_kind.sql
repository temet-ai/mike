-- #626 change B: a session whose kind becomes an operator kind (interactive or unknown) after its
-- turn facts were written makes those turns sources for the semantic worker's turn items, so it
-- wakes the worker with the same notice the turn_facts triggers send. The payload is the same for
-- every row, so one statement that sets many kinds sends one notice.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE TRIGGER trg_sessions_semantic_turn_sources_kind
AFTER UPDATE OF kind ON sessions.sessions
FOR EACH ROW
WHEN (sessions.session_class_of(NEW.kind) = 'operator'
      AND sessions.session_class_of(OLD.kind) IS DISTINCT FROM 'operator')
EXECUTE FUNCTION mike.notify_row_changed_semantic_turn_sources();
