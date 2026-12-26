WITH waiting AS MATERIALIZED (
    SELECT DISTINCT e.consumer, e.destination, e.action, min(e.decided_at) OVER same AS decided_at,
           split_part(split_part(e.destination, ':', 2), '/', 1) AS of,
           split_part(e.destination, '/', 2) AS part
      FROM decisions.effects e
     WHERE e.status = 'intended'
       AND e.decided_at >= $1
       AND e.destination <> ''
       AND e.consumer = ANY ('{check_receipt,fleet_verdict,mailbox,operator_inbox,effort_report,code_finding,commit_report,fleet_problem,stop_hook,gate_mail}'::text[])
    WINDOW same AS (PARTITION BY e.consumer, e.destination)
)
SELECT w.consumer, w.destination, 'tree_check:' || c.id, c.finished_at
  FROM waiting w
  JOIN launch.tree_checks c ON c.id::text = w.of
 WHERE w.consumer = 'check_receipt' AND c.triage IS NOT NULL AND c.finished_at IS NOT NULL
UNION ALL
SELECT w.consumer, w.destination, 'fleet_event:' || e.id, e.occurred_at
  FROM waiting w
  JOIN launch.fleet_events e
    ON e.kind = 'verdict_recorded'
   AND e.payload ->> 'note_uuid' = w.of
   AND e.payload ->> 'criterion' = w.part
 WHERE w.consumer = 'fleet_verdict'
UNION ALL
SELECT w.consumer, w.destination, 'message:' || m.id,
       COALESCE(m.channel_delivered_at, m.sent_at, m.consumed_at)
  FROM waiting w
  JOIN mailbox.messages m ON m.message_uuid::text = w.of
 WHERE w.consumer = 'mailbox'
   AND COALESCE(m.channel_delivered_at, m.sent_at, m.consumed_at) IS NOT NULL
UNION ALL
SELECT w.consumer, w.destination, 'session_note:' || n.id, n.updated_at
  FROM waiting w
  JOIN workspace.session_notes n ON n.note_uuid::text = w.of
 WHERE w.consumer = 'operator_inbox' AND starts_with(w.destination, 'note:')
UNION ALL
SELECT w.consumer, w.destination, 'fleet_event:' || e.id, e.occurred_at
  FROM waiting w
  JOIN launch.fleet_events e
    ON e.payload ->> 'problem_id' = w.of
   AND e.kind = CASE w.consumer WHEN 'operator_inbox' THEN 'problem_escalated' ELSE 'problem_decided' END
 WHERE w.consumer IN ('operator_inbox', 'fleet_problem') AND starts_with(w.destination, 'problem:')
UNION ALL
SELECT w.consumer, w.destination, 'request_effort:' || r.request_id, r.labelled_at
  FROM waiting w
  JOIN launch.request_efforts r ON r.request_id::text = w.of
 WHERE w.consumer = 'effort_report' AND r.record_id IS NOT NULL AND r.labelled_at IS NOT NULL
UNION ALL
SELECT w.consumer, w.destination, 'code_finding:' || f.id, f.answered_at
  FROM waiting w
  JOIN workspace.code_findings f ON f.id::text = w.of
 WHERE w.consumer = 'code_finding' AND f.answered_at >= w.decided_at - interval '1 minute'
UNION ALL
SELECT w.consumer, w.destination, 'session_note:' || n.id, n.created_at
  FROM waiting w
  JOIN workspace.session_notes n
    ON n.kind = 'result'
   AND 'commit' = ANY (n.tags)
   AND n.data ->> 'sha' = w.of
 WHERE w.consumer = 'commit_report'
UNION ALL
SELECT w.consumer, w.destination, 'request:' || q.id, q.created_at
  FROM waiting w
  JOIN LATERAL (
        SELECT x.id, x.created_at
          FROM requests.requests x
         WHERE x.session_id = CASE WHEN w.consumer = 'stop_hook' THEN w.of::bigint END
           AND x.created_at >= w.decided_at - interval '5 seconds'
           AND x.created_at < w.decided_at + interval '5 minutes'
           AND starts_with(x.human_prompt, 'Stop hook feedback:')
         ORDER BY x.created_at
         LIMIT 1
       ) q ON true
 WHERE w.consumer = 'stop_hook' AND w.action = 'pushed_back'
UNION ALL
SELECT w.consumer, w.destination, 'session_turn_end:' || t.session_id, t.ended_at
  FROM waiting w
  JOIN state.session_turn_ends t ON t.session_id::text = w.of
 WHERE w.consumer = 'stop_hook'
   AND w.action = 'let_through'
   AND t.ended_at BETWEEN w.decided_at - interval '10 seconds' AND w.decided_at + interval '1 minute'
UNION ALL
SELECT w.consumer, w.destination, 'request:' || q.id, q.created_at
  FROM waiting w
  JOIN LATERAL (
        SELECT x.id, x.created_at, x.human_prompt
          FROM requests.requests x
         WHERE x.session_id = CASE WHEN w.consumer = 'stop_hook' THEN w.of::bigint END
           AND x.claude_code_agent_id IS NULL
           AND x.turn_origin_id IN (1, 6)
           AND x.created_at > w.decided_at
         ORDER BY x.created_at, x.id
         LIMIT 1
       ) q ON true
 WHERE w.consumer = 'stop_hook'
   AND w.action = 'let_through'
   AND NOT starts_with(COALESCE(q.human_prompt, ''), 'Stop hook feedback:')
   AND NOT EXISTS (SELECT 1
                     FROM state.session_turn_ends t
                    WHERE t.session_id::text = w.of
                      AND t.ended_at BETWEEN w.decided_at - interval '10 seconds'
                                         AND w.decided_at + interval '1 minute')
UNION ALL
SELECT w.consumer, w.destination, 'message:' || min(m.id), min(m.queued_at)
  FROM waiting w
  JOIN mailbox.messages m
    ON m.queued_at >= w.decided_at
   AND m.queued_at < w.decided_at + interval '10 minutes'
   AND starts_with(m.body, '[mike gate]')
   AND strpos(m.body, left(w.of, 10)) > 0
 WHERE w.consumer = 'gate_mail'
 GROUP BY w.consumer, w.destination
