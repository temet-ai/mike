SELECT b.id AS number, b.key, o.point, s.session_uuid,
       coalesce(nullif(btrim(g.display_name), ''), nullif(btrim(left(g.goal, 80)), ''), nullif(btrim(s.title), ''),
                    (SELECT left(btrim(t.user_prompt), 80)
                       FROM memory.operator_turns t
                      WHERE t.session_id = s.id AND t.opened_by = 'operator'
                      ORDER BY t.start_request_id LIMIT 1), 'without a name') AS session_name,
       regexp_replace(p.project_path, '^.*/', '') AS session_project,
       b.drawn_at, b.drawn_at + interval '7 days' AS closes_at
  FROM decisions.blind_checks b
  JOIN decisions.items i ON i.id = b.item_id
  JOIN decisions.opportunities o ON o.id = i.opportunity_id
  JOIN sessions.sessions s ON s.id = b.session_id
  JOIN projects.projects p ON p.id = s.project_id
  LEFT JOIN sessions.session_goals g ON g.session_id = s.id
 WHERE b.answered_at IS NULL
   AND b.drawn_at > now() - interval '7 days'
   AND decisions.is_a_reviewers_session(s.id)
   AND NOT decisions.item_is_left_out(b.item_id)
 ORDER BY b.drawn_at DESC, b.id DESC
