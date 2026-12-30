-- $6: only these turns, also when they are examples already. NULL: every turn that is not one yet.
WITH loads AS MATERIALIZED (
    SELECT DISTINCT ON (q.operator_turn_id, u.input ->> 'skill')
           q.operator_turn_id AS turn_id, u.session_id, u.request_id, u.created_at AS loaded_at,
           u.wire_tool_use_id AS use_id, u.input ->> 'skill' AS skill,
           regexp_replace(u.input ->> 'skill', '^.*:', '') AS short
      FROM tools.uses u
      JOIN requests.requests q ON q.id = u.request_id
      JOIN memory.turn_facts f ON f.operator_turn_id = q.operator_turn_id AND f.prompt_kind = 'genuine'
     WHERE u.tool_name = 'Skill'
       AND u.created_at >= $1
       AND COALESCE(u.input ->> 'skill', '') <> ''
     ORDER BY q.operator_turn_id, u.input ->> 'skill', u.id
), turns AS MATERIALIZED (
    SELECT t.id, t.created_at, t.user_prompt, t.opened_by, t.project_id
      FROM memory.operator_turns t
     WHERE t.id IN (SELECT turn_id FROM loads)
       AND t.id < $5
       AND t.closed_at < now() - interval '10 minutes'
       AND NOT EXISTS (SELECT 1 FROM decisions.learning_examples e
                         JOIN decisions.learning_sources s
                           ON s.point = e.point AND s.source = e.source AND s.version = e.source_version
                        WHERE e.point = 'skill_trigger' AND e.variant = $2
                          AND e.item_key = 'turn:' || t.id || '/skill/round:1'
                          AND t.id <> ALL(coalesce($6::bigint[], '{}')))
       AND ($6::bigint[] IS NULL OR t.id = ANY($6))
     ORDER BY t.id DESC
     LIMIT $3
), due AS MATERIALIZED (
    SELECT l.*, t.created_at AS asked_at, t.user_prompt, t.opened_by, t.project_id
      FROM loads l
      JOIN turns t ON t.id = l.turn_id
), used AS (
    SELECT d.turn_id, d.skill, min(u.created_at) AS applied_at
      FROM due d
      JOIN tools.uses u ON u.session_id = d.session_id
                       AND u.created_at > d.loaded_at
                       AND u.created_at < d.loaded_at + interval '2 hours'
                       AND u.tool_name IN ('Bash', 'Read')
      JOIN requests.requests q ON q.id = u.request_id AND q.operator_turn_id = d.turn_id
     WHERE (u.tool_name = 'Read'
            AND strpos(u.file_path, '/' || d.short || '/') > 0
            AND u.file_path NOT LIKE '%/SKILL.md')
        OR (u.tool_name = 'Bash'
            AND (strpos(u.input ->> 'command', 'skills/' || d.short || '/') > 0
                 OR (d.short ~ '^[A-Za-z0-9_-]+$'
                     AND u.input ->> 'command' ~ ('(^|[\n;&|(]\s*)' || d.short || '\s+[a-z-]'))))
     GROUP BY d.turn_id, d.skill
)
SELECT d.turn_id, d.session_id, decisions.learning_group(d.session_id) AS family, d.asked_at,
       d.user_prompt,
       CASE WHEN sessions.a_program_drives(d.session_id) THEN 'machine' ELSE d.opened_by END AS opened_by,
       d.skill, d.use_id, d.loaded_at, u.applied_at,
       COALESCE(p.project_path, '') AS project, shown.listing
  FROM due d
  LEFT JOIN used u ON u.turn_id = d.turn_id AND u.skill = d.skill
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
 ORDER BY d.turn_id, d.skill
