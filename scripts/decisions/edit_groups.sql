WITH RECURSIVE sessions_in_scope AS (
    SELECT id, parent_session_id FROM sessions.sessions
), family AS (
    SELECT id, id AS root FROM sessions_in_scope WHERE parent_session_id IS NULL
    UNION ALL
    SELECT s.id, f.root FROM sessions_in_scope s JOIN family f ON f.id = s.parent_session_id
), reserved AS (
    SELECT session_id FROM eval.labels WHERE session_id IS NOT NULL
    UNION SELECT session_id FROM memory.ask_ledger_entries WHERE kind_source = 'operator'
)
SELECT f.id, f.root, bool_or(r.session_id IS NOT NULL) OVER (PARTITION BY f.root) AS reserved
FROM family f LEFT JOIN reserved r ON r.session_id = f.id;
