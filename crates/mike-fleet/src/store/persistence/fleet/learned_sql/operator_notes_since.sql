WITH notes AS MATERIALIZED (
    SELECT n.id, n.note_uuid, n.session_id, n.title, n.body, n.status, n.created_at, n.updated_at,
           seat.run_id, seat.seat, s.session_uuid,
           NULLIF(f.definition #>> '{coordinator,session}', '') AS coordinator
      FROM workspace.session_notes n
      JOIN sessions.sessions s ON s.id = n.session_id
      JOIN LATERAL (
            SELECT l.run_id, l.seat
              FROM launch.launches l
             WHERE l.session_uuid = s.session_uuid AND l.run_id IS NOT NULL AND l.seat IS NOT NULL
             ORDER BY l.id DESC
             LIMIT 1
           ) seat ON true
      JOIN launch.fleets f ON f.run_id = seat.run_id
     WHERE n.created_at >= $1
       AND n.status = ANY ('{operator,answered,done,closed,decided}'::text[])
       AND (n.status IN ('operator', 'answered') OR 'operator' = ANY (n.tags)
            OR 'routed-to-coordinator' = ANY (n.tags))
)
SELECT n.note_uuid AS "note_uuid!",
       n.session_id AS "session_id!",
       n.run_id AS "run_id!",
       n.seat AS "seat!",
       n.title AS "title!",
       n.body AS "body!",
       n.created_at AS "created_at!",
       (n.status <> 'operator') AS "is_settled!",
       n.updated_at AS "updated_at!",
       told.id AS "told_id?",
       told.queued_at AS "told_at?",
       told.body AS "told_body?",
       linked.id AS "linked_id?",
       linked.queued_at AS "linked_at?",
       done.id AS "delivered_id?",
       done.occurred_at AS "delivered_at?",
       spoke.id AS "turn_id?",
       spoke.created_at AS "spoke_at?",
       r.state AS "state?",
       r.question_set AS "variant?",
       (r.answers -> 'needs_operator' ->> 'noul')::double precision AS "answer?"
  FROM notes n
  LEFT JOIN sessions.sessions c ON c.session_uuid::text = n.coordinator
  LEFT JOIN LATERAL (
        SELECT m.message_uuid AS id, m.queued_at, m.body
          FROM mailbox.messages m
         WHERE m.from_session_id = c.id
           AND m.to_session_id = n.session_id
           AND m.queued_at > n.created_at
         ORDER BY m.queued_at
         LIMIT 1
       ) told ON true
  LEFT JOIN LATERAL (
        SELECT m.message_uuid AS id, m.queued_at
          FROM mailbox.messages m
         WHERE m.from_session_id = c.id
           AND m.to_session_id = n.session_id
           AND m.queued_at > n.created_at
           AND strpos(m.body, 'question ' || left(replace(n.note_uuid::text, '-', ''), 8)) > 0
         ORDER BY m.queued_at
         LIMIT 1
       ) linked ON true
  LEFT JOIN LATERAL (
        SELECT e.id, e.occurred_at
          FROM launch.fleet_events e
         WHERE e.session_uuid = n.session_uuid
           AND e.run_id = n.run_id
           AND e.kind IN ('report_filed', 'commit_landed')
           AND e.occurred_at > COALESCE(linked.queued_at, told.queued_at)
         ORDER BY e.occurred_at
         LIMIT 1
       ) done ON true
  LEFT JOIN LATERAL (
        SELECT t.id, t.created_at
          FROM memory.operator_turns t
         WHERE t.session_id = ANY (ARRAY[n.session_id, c.id])
           AND t.opened_by = 'operator'
           AND t.created_at > n.created_at
         ORDER BY t.created_at
         LIMIT 1
       ) spoke ON true
  LEFT JOIN LATERAL (
        SELECT NULLIF(d.state, '{}'::jsonb) AS state, d.question_set, d.answers
          FROM decisions.records d
         WHERE d.point = 'needs_operator'
           AND d.mode = 'on'
           AND (d.message_uuid = n.note_uuid
                OR (d.state ->> 'title' = n.title
                    AND d.created_at BETWEEN n.created_at AND n.created_at + interval '5 minutes'))
         ORDER BY d.id DESC
         LIMIT 1
       ) r ON true
 ORDER BY n.id
