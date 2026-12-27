WITH turns AS (
        SELECT t.id, t.created_at, t.closed_at, t.opened_by, f.prompt_kind, e.ended_on,
               e.wait_backing, e.checks_count, e.checks_failed, e.interrupted OR e.aborted AS stopped
          FROM memory.operator_turns t
          JOIN memory.turn_facts f ON f.operator_turn_id = t.id
          LEFT JOIN requests.requests r ON r.id = f.stop_request_id
          LEFT JOIN memory.turn_facts e
            ON e.operator_turn_id = t.id AND (t.closed_at <= $2 OR r.completed_at <= $2)
         WHERE t.session_id = $1
           AND t.created_at <= $2
    ), last_turn AS (
        SELECT * FROM turns ORDER BY id DESC LIMIT 1
    ), last_checks AS (
        SELECT checks_count, checks_failed FROM turns WHERE checks_count > 0 ORDER BY id DESC LIMIT 1
    )
SELECT s.launcher,
       s.kind,
       (SELECT count(*) FROM turns
         WHERE opened_by = 'operator' AND prompt_kind = 'genuine') AS operator_prompts,
       (SELECT count(*) FROM turns) AS turns,
       l.ended_on,
       l.wait_backing,
       COALESCE(l.stopped, false) AS stopped,
       COALESCE(k.checks_count, 0) AS last_checks,
       COALESCE(k.checks_failed, 0) AS last_checks_failed,
       (SELECT count(*) FROM memory.dossier_entries d
         WHERE d.session_id = $1 AND d.kind = 'promise' AND d.recorded_at <= $2
           AND (d.close_recorded_at IS NULL OR d.close_recorded_at > $2)) AS open_promises,
       (SELECT count(DISTINCT c.detail ->> 'sha') FROM workspace.change_events c
         WHERE c.session_id = $1 AND c.kind = 'commit' AND c.at <= $2
           AND c.detail ->> 'author' IN ('shell', 'tool_call', 'fleet_seat_trailer')
           AND NOT c.detail ? 'inferred') AS commits,
       (SELECT count(*) FROM tools.uses u
         WHERE u.session_id = $1 AND u.created_at <= $2
           AND u.tool_name IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')) AS edits,
       (SELECT count(*) FROM tools.uses u
         WHERE u.session_id = $1 AND u.created_at <= $2) AS tool_calls
  FROM sessions.sessions s
  LEFT JOIN last_turn l ON true
  LEFT JOIN last_checks k ON true
 WHERE s.id = $1
