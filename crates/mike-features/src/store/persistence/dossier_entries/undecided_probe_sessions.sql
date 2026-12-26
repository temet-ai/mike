WITH answered AS (
        SELECT jsonb_path_query(r.composed, '$.verdict.sessions[*].session_id')::bigint AS session_id
          FROM decisions.records r
         WHERE r.point = $4
           AND r.applied = 'chosen'
           AND r.created_at >= $1::timestamptz - interval '7 days'
    ), asked AS (
        SELECT r.session_id, max(r.created_at) AS last_at
          FROM decisions.records r
         WHERE r.point = $4
           AND r.created_at >= $1
         GROUP BY r.session_id
    ), undecided AS (
        SELECT s.id, s.last_seen, s.kind_rule
          FROM sessions.sessions s
         WHERE s.last_seen >= $1
           AND (s.kind_rule = 'probe'
                OR sessions.kind_rule_supersedes('probe', s.kind_rule))
           AND s.kind_rule IS DISTINCT FROM 'lane'
           AND NOT EXISTS (SELECT 1 FROM answered a WHERE a.session_id = s.id)
    )
SELECT u.id AS "id!"
  FROM undecided u
  LEFT JOIN asked a ON a.session_id = u.id
  LEFT JOIN LATERAL (
        SELECT count(*) AS prompts, max(char_length(btrim(t.user_prompt))) AS chars
          FROM memory.operator_turns t
         WHERE t.session_id = u.id
           AND (t.opened_by IS NULL OR t.opened_by = 'operator')
  ) typed ON true
 WHERE u.kind_rule = 'probe'
    OR (typed.prompts = 1 AND typed.chars BETWEEN 1 AND $2)
 ORDER BY a.last_at NULLS FIRST, u.last_seen DESC, u.id
 LIMIT $3
