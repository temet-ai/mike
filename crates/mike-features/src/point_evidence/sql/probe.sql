WITH in_question AS (
        SELECT s.id, s.launcher, s.client, s.cwd, s.parent_session_id IS NOT NULL AS continued,
               COALESCE(s.launched_for ->> 'job', s.launched_for ->> 'run_id') AS declared,
               p.project_path
          FROM sessions.sessions s
          JOIN projects.projects p ON p.id = s.project_id
         WHERE s.first_seen >= $1
           AND COALESCE(s.kind, 'unknown') IN ('interactive', 'print', 'unknown')
           AND COALESCE(s.kind_rule, 'none') NOT IN ('entrypoint_sdk', 'path', 'lane')
           AND NOT (sessions.is_driven_by_a_program(s.launcher, s.cwd) AND s.launched_for ->> 'job' IS NULL)
           AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                            WHERE x.session_id = s.id AND x.withdrawn_at IS NULL)
    ), typed AS (
        SELECT t.session_id, t.id AS turn_id, t.created_at, t.closed_at, t.user_prompt,
               row_number() OVER (PARTITION BY t.session_id ORDER BY t.id) AS nth,
               t.opened_by = 'operator' AND f.prompt_kind = 'genuine'
                   AND NOT sessions.is_driven_by_a_program(q.launcher, q.cwd) AS by_the_operator
          FROM memory.operator_turns t
          JOIN in_question q ON q.id = t.session_id
          LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
    ), opened AS (
        SELECT * FROM typed WHERE nth = 1
    ), asked AS (
        SELECT DISTINCT ON (k.session_id) k.session_id, r.created_at, k.chance
          FROM decisions.records r
         CROSS JOIN LATERAL (
               SELECT substring(a.key FROM 9)::bigint AS session_id,
                      (a.value ->> 'noul')::float8 AS chance
                 FROM jsonb_each(r.answers) a
                WHERE a.key ~ '^session_[0-9]+$') k
         WHERE r.point = 'probe_session'
           AND r.created_at >= $1
           AND r.mode = 'on'
           AND r.outcome = 'ok'
         ORDER BY k.session_id, r.id
    ), cases AS (
        SELECT q.*, o.turn_id AS first_turn_id, o.user_prompt AS first_prompt, a.chance,
               COALESCE(a.created_at, o.closed_at, o.created_at) AS decided_at
          FROM in_question q
          JOIN opened o ON o.session_id = q.id
          LEFT JOIN asked a ON a.session_id = q.id
         WHERE a.session_id IS NOT NULL
            OR char_length(btrim(o.user_prompt)) BETWEEN 1 AND 160
    ), commits AS (
        SELECT c.id AS session_id, ce.id, ce.at, ce.at <= c.decided_at AS before
          FROM cases c
          JOIN workspace.change_events ce ON ce.session_id = c.id
         WHERE ce.kind = 'commit'
           AND ce.detail ->> 'author' IN ('shell', 'tool_call', 'fleet_seat_trailer')
           AND NOT ce.detail ? 'inferred'
    ), prompts AS (
        SELECT c.id AS session_id, y.turn_id, y.created_at, y.created_at <= c.decided_at AS before,
               row_number() OVER (PARTITION BY c.id ORDER BY y.turn_id) AS nth
          FROM cases c
          JOIN typed y ON y.session_id = c.id AND y.by_the_operator
    ), work AS (
        SELECT c.id AS session_id, count(*) AS tool_calls,
               count(*) FILTER (WHERE u.tool_name IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')) AS edits
          FROM cases c
          JOIN tools.uses u ON u.session_id = c.id AND u.created_at <= c.decided_at
         GROUP BY c.id
    ), committed AS (
        SELECT DISTINCT ON (session_id) session_id, id, at
          FROM commits WHERE NOT before ORDER BY session_id, at, id
    ), counts AS (
        SELECT session_id, count(*) FILTER (WHERE of = 'commit') AS commits,
               count(*) FILTER (WHERE of = 'prompt') AS operator_prompts,
               count(*) FILTER (WHERE of = 'turn') AS turns
          FROM (SELECT session_id, 'commit' AS of FROM commits WHERE before
                UNION ALL
                SELECT session_id, 'prompt' FROM prompts WHERE before
                UNION ALL
                SELECT c.id, 'turn'
                  FROM cases c
                  JOIN memory.operator_turns t ON t.session_id = c.id AND t.created_at <= c.decided_at
                UNION ALL
                SELECT id, 'case' FROM cases) seen
         GROUP BY session_id
    )
SELECT c.id AS session_id, c.launcher, c.client, c.cwd, c.continued, c.declared, c.project_path,
       c.first_turn_id, c.first_prompt, c.chance, c.decided_at,
       n.commits, n.operator_prompts, n.turns,
       COALESCE(w.tool_calls, 0) AS tool_calls, COALESCE(w.edits, 0) AS edits,
       m.id AS commit_event_id, m.at AS commit_at,
       t.turn_id AS third_prompt_turn_id, t.created_at AS third_prompt_at,
       decisions.learning_group(c.id) AS group_key
  FROM cases c
  JOIN counts n ON n.session_id = c.id
  LEFT JOIN work w ON w.session_id = c.id
  LEFT JOIN committed m ON m.session_id = c.id
  LEFT JOIN prompts t ON t.session_id = c.id AND t.nth = 3 AND NOT t.before
 ORDER BY c.id
