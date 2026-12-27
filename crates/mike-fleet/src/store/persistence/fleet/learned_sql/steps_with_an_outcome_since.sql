WITH steps AS MATERIALIZED (
    SELECT e.request_id, e.run_id, e.seat, e.session_id, e.trigger, e.created_at
      FROM launch.request_efforts e
     WHERE e.created_at >= $1
       AND e.trigger = ANY ('{tool_result,mail,operator,wakeup}'::text[])
       AND e.decided_by IS DISTINCT FROM 'tools'
),
used AS MATERIALIZED (
    SELECT s.request_id,
           string_agg(u.tool_name || ': ' || left(COALESCE(u.input ->> 'command', u.input ->> 'file_path',
                                                           u.input ->> 'pattern', ''), 120),
                      E'\n' ORDER BY u.id) AS tools,
           string_agg(COALESCE(u.file_path, u.input ->> 'command', u.input ->> 'path'), E'\n') AS named,
           min(u.created_at) AS began_at,
           max(r.created_at) AS ended_at,
           count(*) AS calls,
           count(*) FILTER (WHERE u.tool_name ~ '(send_session_message|send_mail|write_session_note|ask_question|fleet_report)$')
               AS told_calls,
           bool_and(u.tool_name IN ('Monitor', 'mcp__mike__wait_for')
                    OR (u.tool_name = 'Bash' AND u.input ->> 'command' ~ '\m(sleep|wait) *[0-9$]')) AS only_waits
      FROM steps s
      JOIN tools.uses u ON u.request_id = s.request_id
      LEFT JOIN tools.results r ON r.tool_use_id = u.id
     GROUP BY s.request_id
),
commits AS MATERIALIZED (
    SELECT e.id, e.session_id, e.at, p.path
      FROM workspace.change_events e
     CROSS JOIN LATERAL unnest(e.paths) AS p(path)
     WHERE e.kind = 'commit'
       AND e.at >= $1
       AND e.session_id IN (SELECT s.session_id FROM steps s)
       AND cardinality(e.paths) <= 60
       AND strpos(p.path, '/') > 0
),
landed AS (
    SELECT DISTINCT ON (s.request_id) s.request_id, c.id, c.at
      FROM steps s
      JOIN used u    ON u.request_id = s.request_id
      JOIN commits c ON c.session_id = s.session_id
                    AND c.at > u.began_at
                    AND c.at < u.began_at + interval '6 hours'
                    AND strpos(u.named, c.path) > 0
     ORDER BY s.request_id, c.at, c.id
),
told AS (
    SELECT DISTINCT ON (s.request_id) s.request_id, m.message_uuid AS id, m.queued_at AS at
      FROM steps s
      JOIN used u             ON u.request_id = s.request_id AND u.told_calls = u.calls
      JOIN mailbox.messages m ON m.from_session_id = s.session_id
                             AND m.queued_at BETWEEN u.began_at - interval '1 second' AND u.ended_at + interval '1 second'
     ORDER BY s.request_id, m.queued_at, m.id
),
released AS (
    SELECT DISTINCT ON (s.request_id) s.request_id, t.id, t.finished_at AS at
      FROM steps s
      JOIN used u ON u.request_id = s.request_id AND u.only_waits
      JOIN launch.tree_checks t
        ON split_part(t.run_id, '#', 1) = s.run_id
       AND s.seat = ANY (t.askers)
       AND t.started_at < u.began_at
       AND t.finished_at BETWEEN u.began_at AND u.ended_at + interval '5 seconds'
     ORDER BY s.request_id, t.finished_at DESC, t.id
)
SELECT s.request_id,
       s.run_id,
       s.seat,
       s.session_id,
       s.trigger,
       left(q.human_prompt, 800) AS prompt,
       q.created_at,
       u.tools,
       extract(epoch FROM u.ended_at - u.began_at)::bigint AS seconds,
       EXISTS (SELECT 1 FROM launch.tree_checks c
                WHERE split_part(c.run_id, '#', 1) = s.run_id
                  AND s.seat = ANY (c.askers)
                  AND c.started_at <= q.created_at
                  AND (c.finished_at IS NULL OR c.finished_at > q.created_at)) AS own_check_running,
       l.id AS commit_event,
       l.at AS committed_at,
       m.id AS message_uuid,
       m.at AS told_at,
       w.id AS awaited_check,
       w.at AS check_ended_at
  FROM steps s
  JOIN used u ON u.request_id = s.request_id
  JOIN requests.requests q ON q.id = s.request_id
  LEFT JOIN landed l   ON l.request_id = s.request_id
  LEFT JOIN told m     ON m.request_id = s.request_id
  LEFT JOIN released w ON w.request_id = s.request_id
 WHERE num_nonnulls(l.id::text, m.id::text, w.id::text) > 0
 ORDER BY s.request_id
