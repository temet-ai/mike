WITH wanted AS (
    SELECT t.id AS turn_id, t.session_id, t.created_at, t.closed_at
      FROM memory.operator_turns t
     WHERE t.id = ANY($1) AND t.closed_at IS NOT NULL
), made AS (
    SELECT w.turn_id, w.closed_at, u.id AS use_id, u.request_id, u.ord, u.tool_name, u.file_path,
           u.created_at, q.claude_code_agent_id IS NOT NULL AS by_an_agent,
           u.input ->> 'command' AS command,
           CASE WHEN u.tool_name = 'exec' THEN u.input ->> 'input' END AS script,
           count(*) OVER (PARTITION BY u.request_id) = 1 AS is_alone
      FROM wanted w
      JOIN requests.requests q ON q.operator_turn_id = w.turn_id
      JOIN tools.uses u ON u.request_id = q.id AND u.created_at <= w.closed_at
), moves AS (
    SELECT w.turn_id, c.id, c.kind, c.detail ->> 'author' AS author,
           coalesce((c.detail ->> 'committed_at')::timestamptz, c.at) AS made_at,
           (c.detail ->> 'named_by_tool_use_id')::bigint AS named_use_id,
           left(coalesce(c.detail ->> 'sha', c.detail ->> 'new'), 7) AS commit_id
      FROM wanted w
      JOIN workspace.change_events c
        ON c.session_id = w.session_id AND c.kind IN ('commit', 'push')
       AND c.at BETWEEN w.created_at AND w.closed_at
), named AS (
    SELECT v.turn_id, v.id, v.kind, v.commit_id, m.use_id, m.closed_at
      FROM moves v
      JOIN made m ON m.use_id = v.named_use_id AND m.turn_id = v.turn_id
     WHERE v.author = 'shell'
), running AS (
    SELECT v.turn_id, v.id, v.kind, v.commit_id, m.use_id
      FROM moves v
      JOIN made m ON m.turn_id = v.turn_id AND m.created_at <= v.made_at + interval '1 second'
      JOIN tools.results r
        ON r.tool_use_id = m.use_id AND r.created_at >= v.made_at AND r.created_at <= m.closed_at
     WHERE v.author = 'fleet_seat_trailer' AND v.kind = 'commit' AND length(v.commit_id) = 7
), tied AS (
    SELECT n.turn_id, n.id, n.kind, n.use_id,
           coalesce(length(n.commit_id) = 7 AND position(n.commit_id IN r.content::text) > 0, false) AS is_printed
      FROM named n
      LEFT JOIN tools.results r ON r.tool_use_id = n.use_id AND r.created_at <= n.closed_at
     UNION ALL
    SELECT DISTINCT ON (g.id) g.turn_id, g.id, g.kind, g.use_id, true
      FROM running g
      JOIN tools.results r ON r.tool_use_id = g.use_id
     WHERE position(g.commit_id IN r.content::text) > 0
), doubted AS (
    SELECT v.turn_id
      FROM moves v
      LEFT JOIN tied t ON t.id = v.id AND t.turn_id = v.turn_id AND t.is_printed
     GROUP BY v.turn_id
    HAVING bool_or(t.id IS NULL)
), shipped AS (
    SELECT turn_id, use_id,
           coalesce(array_agg(id ORDER BY id) FILTER (WHERE is_printed AND kind = 'commit'), '{}') AS commit_events,
           coalesce(array_agg(id ORDER BY id) FILTER (WHERE is_printed AND kind = 'push'), '{}') AS push_events,
           bool_or(NOT is_printed) AS likely_moved_a_ref
      FROM tied
     GROUP BY turn_id, use_id
)
SELECT m.turn_id, m.use_id, m.tool_name, m.file_path, m.command, m.script, m.by_an_agent, m.is_alone,
       r.is_error, said.body AS result_text,
       (extract(epoch FROM r.created_at - m.created_at) * 1000)::bigint AS took_ms,
       coalesce(s.commit_events, '{}') AS commit_events,
       coalesce(s.push_events, '{}') AS push_events,
       coalesce(s.likely_moved_a_ref, false) AS likely_moved_a_ref,
       d.turn_id IS NOT NULL AS has_a_doubtful_move
  FROM made m
  LEFT JOIN tools.results r ON r.tool_use_id = m.use_id AND r.created_at <= m.closed_at
  LEFT JOIN LATERAL (
       SELECT CASE WHEN jsonb_typeof(r.content) = 'string' THEN r.content #>> '{}'
                   WHEN jsonb_typeof(r.content) = 'array'
                   THEN (SELECT string_agg(block ->> 'text', E'\n')
                           FROM jsonb_array_elements(r.content) block)
              END AS body
        WHERE m.command IS NOT NULL OR m.script IS NOT NULL
  ) said ON true
  LEFT JOIN shipped s ON s.turn_id = m.turn_id AND s.use_id = m.use_id
  LEFT JOIN doubted d ON d.turn_id = m.turn_id
 ORDER BY m.turn_id, m.request_id, m.ord
