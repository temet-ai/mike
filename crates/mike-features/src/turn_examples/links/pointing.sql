WITH said AS (
    SELECT t.start_request_id AS message_id, t.session_id, t.created_at, t.user_prompt,
           left(btrim(regexp_replace(lower(t.user_prompt), '[\W\d_]+', ' ', 'g')), 32) AS opening
      FROM memory.operator_turns t
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.prompt_kind = 'genuine'
     WHERE t.opened_by = 'operator' AND t.created_at >= $2
), sent_around AS (
    SELECT opening FROM said GROUP BY opening HAVING count(DISTINCT session_id) >= $3
)
SELECT k.message_id
  FROM said s
  JOIN memory.reply_links k ON k.message_id = s.message_id
 WHERE (s.created_at >= $1 OR k.asked_at >= $1)
   AND k.later_turn_id IS NOT NULL
   AND k.earlier_turn_id IS NOT NULL
   AND (k.is_quoted
        OR s.user_prompt ~ '#[0-9]{2,}|/(pull|issues|merge_requests)/[0-9]{2,}|\m[0-9a-f]{7,40}\M')
   AND NOT EXISTS (SELECT 1 FROM sent_around a WHERE a.opening = s.opening)
 ORDER BY k.message_id
