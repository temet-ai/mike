-- $5: only these turns, also when they are examples already. NULL: every turn that is not one yet.
WITH due AS MATERIALIZED (
    SELECT t.id AS turn_id, t.session_id, t.created_at AS asked_at, t.user_prompt, t.opened_by,
           t.project_id, last.id AS request_id
      FROM memory.operator_turns t
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.prompt_kind = 'genuine'
     CROSS JOIN LATERAL (
           SELECT max(q.id) AS id FROM requests.requests q WHERE q.operator_turn_id = t.id) last
     WHERE t.created_at >= $1
       AND t.opened_by = 'operator'
       AND t.closed_at < now() - interval '10 minutes'
       AND (t.user_prompt ~* '\mskill\M' OR t.user_prompt ~ '(^|\s)/[a-z][a-z0-9:_-]*(\s|$|[,.;?!])')
       AND last.id IS NOT NULL
       AND NOT sessions.a_program_drives(t.session_id)
       AND NOT EXISTS (SELECT 1 FROM tools.uses u
                         JOIN requests.requests q ON q.id = u.request_id
                        WHERE u.session_id = t.session_id AND u.tool_name = 'Skill'
                          AND q.operator_turn_id = t.id)
       AND NOT EXISTS (SELECT 1 FROM decisions.learning_examples e
                         JOIN decisions.learning_sources s
                           ON s.point = e.point AND s.source = e.source AND s.version = e.source_version
                        WHERE e.point = 'skill_trigger' AND e.variant = $2
                          AND e.item_key = 'turn:' || t.id || '/skill/round:1'
                          AND t.id <> ALL(coalesce($5::bigint[], '{}')))
       AND ($5::bigint[] IS NULL OR t.id = ANY($5))
     ORDER BY t.id DESC
     LIMIT $3
)
SELECT d.turn_id, d.session_id, decisions.learning_group(d.session_id) AS family, d.asked_at,
       d.user_prompt, d.opened_by, '' AS skill, '' AS use_id, d.asked_at AS loaded_at,
       NULL::timestamptz AS applied_at, COALESCE(p.project_path, '') AS project, shown.listing
  FROM due d
  LEFT JOIN projects.projects p ON p.id = d.project_id
  LEFT JOIN LATERAL (
       SELECT m.body AS listing
         FROM (SELECT r.id
                 FROM requests.requests r
                WHERE r.session_id = d.session_id AND r.id <= d.request_id
                  AND r.request_body_size > 20000
                ORDER BY r.id
                LIMIT 4) r
         JOIN requests.messages x ON x.request_id = r.id AND x.ord < 8
         JOIN messages.messages m ON m.id = x.message_id
                                 AND m.byte_size BETWEEN 2000 AND 600000
        WHERE strpos(m.body::text, $4) > 0
        ORDER BY r.id, x.ord
        LIMIT 1) shown ON true
 ORDER BY d.turn_id
