SELECT s.id AS session_id,
       s.launcher AS launcher,
       s.client AS client,
       sessions.a_program_drives(s.id) AS driven_by_a_program,
       s.parent_session_id IS NOT NULL AS continued,
       COALESCE(s.launched_for ->> 'job', s.launched_for ->> 'run_id') AS declared,
       COALESCE(c.commits, 0) AS commits,
       COALESCE(u.edits, 0) AS edits,
       COALESCE(u.tool_calls, 0) AS tool_calls,
       COALESCE(t.operator_prompts, 0) AS operator_prompts,
       c.first_commit_at AS first_commit_at,
       t.third_prompt_at AS third_prompt_at
  FROM sessions.sessions s
  LEFT JOIN (
       SELECT ce.session_id, count(DISTINCT ce.detail ->> 'sha') AS commits,
              min(ce.at) AS first_commit_at
         FROM workspace.change_events ce
        WHERE ce.session_id = ANY($1)
          AND ce.kind = 'commit'
          AND ce.detail ->> 'author' IN ('shell', 'tool_call', 'fleet_seat_trailer')
          AND NOT ce.detail ? 'inferred'
          AND ce.at <= $2
        GROUP BY ce.session_id
  ) c ON c.session_id = s.id
  LEFT JOIN (
       SELECT x.session_id, count(*) AS tool_calls,
              count(*) FILTER (WHERE x.tool_name IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')) AS edits
         FROM tools.uses x
        WHERE x.session_id = ANY($1)
          AND x.created_at <= $2
        GROUP BY x.session_id
  ) u ON u.session_id = s.id
  LEFT JOIN (
       SELECT p.session_id, count(*) AS operator_prompts,
              min(p.created_at) FILTER (WHERE p.nth = 3) AS third_prompt_at
         FROM (SELECT ot.session_id, ot.created_at,
                      row_number() OVER (PARTITION BY ot.session_id ORDER BY ot.id) AS nth
                 FROM memory.operator_turns ot
                 JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
                WHERE ot.session_id = ANY($1)
                  AND ot.opened_by = 'operator'
                  AND f.prompt_kind = 'genuine'
                  AND ot.created_at <= $2) p
        GROUP BY p.session_id
  ) t ON t.session_id = s.id
 WHERE s.id = ANY($1)
 ORDER BY s.id
