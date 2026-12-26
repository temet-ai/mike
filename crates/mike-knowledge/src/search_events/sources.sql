-- The rows whose text the results of a search show, and the session and turn that searched.
-- $1: the references of the results, $2: the session that asked, or null.
-- One result can come from several rows: a mail thread is its messages, an answered question has two sessions.
-- A result without a row here is a document, or something made from many sessions, such as a work thread.
WITH named AS MATERIALIZED (
    SELECT r.reference, split_part(r.reference, ':', 1) AS kind,
           CASE WHEN r.key ~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' THEN r.key::uuid END AS as_uuid,
           CASE WHEN r.key ~ '^[0-9]{1,18}$' THEN r.key::bigint END AS as_number
      FROM (SELECT DISTINCT x.reference, substr(x.reference, strpos(x.reference, ':') + 1) AS key
              FROM unnest($1::text[]) AS x (reference)) r
), asker AS MATERIALIZED (
    SELECT s.id, newest.id AS turn_id
      FROM sessions.sessions s
      LEFT JOIN LATERAL (
           SELECT t.id FROM memory.operator_turns t
            WHERE t.session_id = s.id ORDER BY t.id DESC LIMIT 1) newest ON true
     WHERE s.session_uuid = $2::uuid
)
SELECT NULL::text AS reference, 'session' AS kind, a.id::text AS id FROM asker a
UNION
SELECT NULL, 'turn', a.turn_id::text FROM asker a WHERE a.turn_id IS NOT NULL
UNION
SELECT n.reference, n.kind, n.as_number::text
  FROM named n WHERE n.kind IN ('turn', 'request') AND n.as_number IS NOT NULL
UNION
SELECT n.reference, 'message', n.as_uuid::text
  FROM named n WHERE n.kind = 'mail' AND n.as_uuid IS NOT NULL
UNION
SELECT n.reference, 'session', s.id::text
  FROM named n JOIN sessions.sessions s ON s.session_uuid = n.as_uuid
 WHERE n.kind IN ('session', 'learning')
UNION
SELECT n.reference, 'lesson', l.id::text
  FROM named n JOIN memory.lessons l ON l.uuid = n.as_uuid
 WHERE n.kind = 'lesson'
UNION
SELECT n.reference, 'session', o.session_id::text
  FROM named n JOIN workspace.session_notes o ON o.note_uuid = n.as_uuid
 WHERE n.kind = 'note'
UNION
SELECT n.reference, 'turn', v.operator_turn_id::text
  FROM named n JOIN memory.turn_verdicts v ON v.id = n.as_number
 WHERE n.kind IN ('unmet_ask', 'correction')
UNION
SELECT n.reference, CASE WHEN e.operator_turn_id IS NULL THEN 'session' ELSE 'turn' END,
       coalesce(e.operator_turn_id, e.session_id)::text
  FROM named n JOIN memory.dossier_entries e ON e.id = n.as_number
 WHERE n.kind = 'promise'
UNION
SELECT n.reference, 'session', s.id::text
  FROM named n
  JOIN work.thread_log e ON e.id = n.as_number
  JOIN sessions.sessions s ON s.session_uuid = e.session_uuid
 WHERE n.kind = 'thread_entry'
UNION
SELECT n.reference, 'session', party.session_id::text
  FROM named n
  JOIN workspace.questions q ON q.question_uuid = n.as_uuid
 CROSS JOIN LATERAL (VALUES (q.asker_session_id), (q.settled_by_session_id)) AS party (session_id)
 WHERE n.kind = 'question_answer' AND party.session_id IS NOT NULL
UNION
SELECT n.reference, 'message', m.message_uuid::text
  FROM named n
  JOIN mailbox.threads t ON t.thread_uuid = n.as_uuid
  JOIN mailbox.messages m ON m.thread_id = t.id
 WHERE n.kind = 'thread'
