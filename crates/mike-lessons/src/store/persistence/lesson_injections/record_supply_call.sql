INSERT INTO memory.lesson_supply_calls
    (session_id, route, pool, not_injection, agent, own, held, topic_withheld, jev_held_earlier,
     below_floor, over_budget, jev_held, best_score, floor, semantic_ready, supplied, reason,
     situation_held, unlikely, best_probability, not_yet, no_answer)
SELECT s.id, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
       $19, $20, $21, $22
  FROM sessions.sessions s
 WHERE s.session_uuid = $1::text::uuid
