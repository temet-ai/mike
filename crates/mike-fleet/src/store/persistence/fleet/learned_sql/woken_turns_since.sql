WITH seats AS MATERIALIZED (
    SELECT DISTINCT ON (s.id) s.id AS session_id, l.run_id, l.seat
      FROM launch.launches l
      JOIN sessions.sessions s ON s.session_uuid = l.session_uuid
     WHERE l.run_id IS NOT NULL
       AND l.seat IS NOT NULL
       AND l.seat !~* '(coordinator|acceptance)'
     ORDER BY s.id, l.id
),
mail AS MATERIALIZED (
    SELECT m.id, m.message_uuid, m.body, m.queued_at, m.channel_delivered_at AS delivered_at,
           t.session_id, t.run_id, t.seat, f.seat AS sender_seat, m.from_session_id
      FROM mailbox.messages m
      JOIN seats t ON t.session_id = m.to_session_id
      JOIN seats f ON f.session_id = m.from_session_id AND f.run_id = t.run_id
     WHERE m.queued_at >= $1
       AND m.in_reply_to_id IS NULL
       AND m.channel_delivered_at IS NOT NULL
),
woken AS (
    SELECT m.*, q.id AS request_id, q.operator_turn_id
      FROM mail m
     CROSS JOIN LATERAL (
            SELECT r.id, r.created_at, r.turn_type_id, r.operator_turn_id
              FROM requests.requests r
             WHERE r.session_id = m.session_id
               AND r.claude_code_agent_id IS NULL
               AND r.created_at >= m.delivered_at
             ORDER BY r.created_at, r.id
             LIMIT 1
           ) q
     CROSS JOIN LATERAL (
            SELECT r.completed_at
              FROM requests.requests r
             WHERE r.session_id = m.session_id
               AND r.claude_code_agent_id IS NULL
               AND r.created_at < m.delivered_at
             ORDER BY r.created_at DESC, r.id DESC
             LIMIT 1
           ) before
     WHERE q.turn_type_id = 1
       AND q.created_at < m.delivered_at + interval '20 seconds'
       AND before.completed_at < m.delivered_at - interval '5 seconds'
)
SELECT w.message_uuid,
       w.body,
       w.queued_at,
       w.session_id,
       w.run_id,
       w.sender_seat,
       t.id AS turn_id,
       t.closed_at,
       t.tool_call_count,
       other.mail AS other_mail,
       landed.id AS commit_event,
       landed.at AS committed_at,
       landed.paths,
       later.id AS later_event,
       later.at AS later_at,
       later.paths AS later_paths,
       EXISTS (SELECT 1
                 FROM workspace.questions b
                WHERE b.asker_session_id = w.from_session_id
                  AND b.to_session_id = w.session_id
                  AND b.blocked
                  AND b.created_at <= t.closed_at
                  AND (b.settled_at IS NULL OR b.settled_at >= w.queued_at)) AS sender_blocked,
       d.state,
       d.question_set AS variant,
       d.answers,
       task.files AS task_files
  FROM woken w
  JOIN memory.operator_turns t ON t.id = w.operator_turn_id
                              AND t.start_request_id = w.request_id
                              AND t.closed_at IS NOT NULL
 CROSS JOIN LATERAL (
        SELECT count(*) AS mail
          FROM mailbox.messages o
         WHERE o.to_session_id = w.session_id
           AND o.id <> w.id
           AND o.channel_delivered_at BETWEEN w.delivered_at - interval '20 seconds' AND t.closed_at
       ) other
  LEFT JOIN LATERAL (
        SELECT e.id, e.at, e.paths
          FROM workspace.change_events e
         WHERE e.kind = 'commit'
           AND e.session_id = w.session_id
           AND e.at > w.delivered_at
           AND e.at <= t.closed_at
         ORDER BY e.at, e.id
         LIMIT 1
       ) landed ON true
  LEFT JOIN LATERAL (
        SELECT e.id, e.at, e.paths
          FROM memory.operator_turns n
          JOIN workspace.change_events e
            ON e.session_id = n.session_id
           AND e.kind = 'commit'
           AND e.at > n.created_at
           AND e.at <= n.closed_at
         WHERE n.session_id = w.session_id
           AND n.created_at > t.closed_at
           AND n.created_at < t.closed_at + interval '6 hours'
         ORDER BY e.at, e.id
         LIMIT 1
       ) later ON true
  LEFT JOIN LATERAL (
        SELECT NULLIF(r.state, '{}'::jsonb) AS state, r.question_set, r.answers
          FROM decisions.records r
         WHERE r.point = 'fleet_wake_check'
           AND r.mode = 'on'
           AND r.message_uuid = w.message_uuid
         ORDER BY r.id DESC
         LIMIT 1
       ) d ON true
  LEFT JOIN LATERAL (
        SELECT array_agg(file.path) AS files
          FROM launch.fleets f
         CROSS JOIN LATERAL jsonb_array_elements_text(
                    f.definition -> 'tasks' -> substring(w.seat FROM '[^-]+$') -> 'files') AS file(path)
         WHERE f.run_id = w.run_id
           AND jsonb_typeof(f.definition -> 'tasks' -> substring(w.seat FROM '[^-]+$') -> 'files') = 'array'
       ) task ON true
 ORDER BY w.id
