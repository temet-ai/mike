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
           c.detail ? 'brought_by' AS was_brought_in,
           coalesce(c.detail ->> 'sha', c.detail ->> 'new') AS new_id
      FROM wanted w
      JOIN workspace.change_events c
        ON c.session_id = w.session_id AND c.kind IN ('commit', 'push')
       AND c.at BETWEEN w.created_at AND w.closed_at
), beside AS (
    SELECT v.turn_id, v.id, v.kind, v.new_id, m.use_id, m.closed_at, 'named' AS tied_by
      FROM moves v
      JOIN made m ON m.use_id = v.named_use_id AND m.turn_id = v.turn_id
     WHERE v.author = 'shell'
     UNION ALL
    SELECT v.turn_id, v.id, v.kind, v.new_id, m.use_id, m.closed_at,
           CASE v.author WHEN 'shell' THEN 'only_running' ELSE 'trailer' END
      FROM moves v
      JOIN made m ON m.turn_id = v.turn_id AND m.created_at <= v.made_at + interval '1 second'
      JOIN tools.results r
        ON r.tool_use_id = m.use_id AND r.created_at >= v.made_at AND r.created_at <= m.closed_at
     WHERE (v.author = 'fleet_seat_trailer' AND v.kind = 'commit')
        OR (v.author = 'shell' AND v.named_use_id IS NULL AND NOT v.was_brought_in
            AND r.is_error IS NOT TRUE)
), shown AS (
    SELECT b.turn_id, b.id, b.kind, b.use_id, b.tied_by,
           CASE WHEN length(b.new_id) >= 7 AND position(left(b.new_id, 7) IN r.content::text) > 0
                THEN coalesce(starts_with(b.new_id, substring(r.content::text
                         FROM '(?<![0-9a-f])' || left(b.new_id, 7) || '[0-9a-f]*(?![0-9a-z])')), false)
                ELSE false END AS is_printed
      FROM beside b
      LEFT JOIN tools.results r ON r.tool_use_id = b.use_id AND r.created_at <= b.closed_at
), tied AS (
    SELECT s.turn_id, s.id, s.kind, s.use_id, s.tied_by, s.is_printed
      FROM (SELECT o.*, count(*) FILTER (WHERE o.is_printed) OVER (PARTITION BY o.turn_id, o.id) AS printed_by
              FROM shown o) s
     WHERE s.tied_by = 'named' OR (s.is_printed AND s.printed_by = 1)
), doubted AS (
    SELECT v.turn_id
      FROM moves v
      LEFT JOIN tied t ON t.id = v.id AND t.turn_id = v.turn_id AND t.is_printed
     GROUP BY v.turn_id
    HAVING bool_or(t.id IS NULL)
), shipped AS (
    SELECT turn_id, use_id,
           array_agg(id ORDER BY id) FILTER (WHERE is_printed AND kind = 'commit' AND tied_by <> 'only_running') AS commit_events,
           array_agg(id ORDER BY id) FILTER (WHERE is_printed AND kind = 'push' AND tied_by <> 'only_running') AS push_events,
           array_agg(id ORDER BY id) FILTER (WHERE kind = 'commit' AND tied_by = 'only_running') AS unnamed_commits,
           array_agg(id ORDER BY id) FILTER (WHERE kind = 'push' AND tied_by = 'only_running') AS unnamed_pushes,
           bool_or(NOT is_printed) AS likely_moved_a_ref
      FROM tied
     GROUP BY turn_id, use_id
)
SELECT m.turn_id, m.use_id, m.tool_name, m.file_path, m.command, m.script, m.by_an_agent, m.is_alone,
       r.is_error, said.body AS result_text,
       (extract(epoch FROM r.created_at - m.created_at) * 1000)::bigint AS took_ms,
       coalesce(s.commit_events, '{}') AS commit_events,
       coalesce(s.push_events, '{}') AS push_events,
       coalesce(s.unnamed_commits, '{}') AS unnamed_commits,
       coalesce(s.unnamed_pushes, '{}') AS unnamed_pushes,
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
