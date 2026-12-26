WITH typed AS (
        SELECT t.session_id, max(t.created_at) AS last_prompt_at
          FROM memory.operator_turns t
         WHERE t.opened_by = 'operator'
           AND t.created_at > now() - interval '3 days'
         GROUP BY t.session_id
    )
SELECT s.session_uuid AS id,
       coalesce(nullif(btrim(g.display_name), ''), nullif(btrim(left(g.goal, 80)), ''), nullif(btrim(s.title), ''),
                    (SELECT left(btrim(t.user_prompt), 80)
                       FROM memory.operator_turns t
                      WHERE t.session_id = s.id AND t.opened_by = 'operator'
                      ORDER BY t.start_request_id LIMIT 1), 'without a name') AS name,
       regexp_replace(p.project_path, '^.*/', '') AS project, y.last_prompt_at
  FROM typed y
  JOIN sessions.sessions s ON s.id = y.session_id AND s.ended_at IS NULL
  JOIN projects.projects p ON p.id = s.project_id
  LEFT JOIN sessions.session_goals g ON g.session_id = s.id
 WHERE decisions.is_a_reviewers_session(s.id)
 ORDER BY y.last_prompt_at DESC
