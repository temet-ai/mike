WITH shown AS (
        SELECT b.id AS number, d.point, b.drawn_at, b.drawn_at + interval '7 days' AS closes_at,
               d.decided_at, s.session_uuid,
               coalesce(nullif(btrim(g.display_name), ''), nullif(btrim(left(g.goal, 80)), ''), nullif(btrim(s.title), ''),
                            (SELECT left(btrim(t.user_prompt), 80)
                               FROM memory.operator_turns t
                              WHERE t.session_id = s.id AND t.opened_by = 'operator'
                              ORDER BY t.start_request_id LIMIT 1), 'without a name') AS session_name,
               regexp_replace(p.project_path, '^.*/', '') AS session_project,
               d.question_key, d.question, b.offered, d.state AS facts, d.operator_turn_id, n.missing, n.cut
          FROM decisions.blind_checks b
          JOIN decisions.decided_items d ON d.item_id = b.item_id
          JOIN decisions.snapshots n ON n.opportunity_id = d.opportunity_id
          JOIN sessions.sessions s ON s.id = b.session_id
          JOIN projects.projects p ON p.id = s.project_id
          LEFT JOIN sessions.session_goals g ON g.session_id = s.id
         WHERE b.key = $1
           AND decisions.is_a_reviewers_session(b.session_id)
           AND NOT decisions.item_is_left_out(b.item_id)
           AND d.state IS NOT NULL
           AND d.question IS NOT NULL
    ), opened AS (
        UPDATE decisions.blind_checks b
           SET opened_at = now()
          FROM shown s
         WHERE b.id = s.number
           AND b.opened_at IS NULL
    )
SELECT * FROM shown
