SELECT i.lesson_id AS "lesson_id!", i.session_id, i.supplied_at,
       i.route <> 'standing' AND i.score IS NOT NULL AS "chosen!",
       i.score, i.situation_score, coalesce(i.fan, asked.fan) AS fan,
       coalesce(i.matched_by_words, NOT asked.semantic_ready, i.score < 0.4, false) AS "by_words!",
       coalesce(v.hand_verdict, v.verdict) AS "verdict!",
       v.hand_verdict IS NULL AND v.question_set IS NOT NULL AS "by_jev!"
  FROM memory.supplied_items i
  JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  LEFT JOIN LATERAL (
       SELECT c.situation_held + c.unlikely + c.over_budget + c.jev_held + c.supplied AS fan,
              c.semantic_ready
         FROM memory.lesson_supply_calls c
        WHERE i.fan IS NULL AND i.score IS NOT NULL
          AND c.session_id = i.session_id
          AND (c.route = 'proxy') = (i.route = 'proxy')
          AND c.called_at BETWEEN i.supplied_at - interval '5 minutes'
                              AND i.supplied_at + interval '5 seconds'
          AND c.supplied > 0
        ORDER BY greatest(c.called_at - i.supplied_at, i.supplied_at - c.called_at)
        LIMIT 1) asked ON true
 WHERE i.item_kind = 'lesson'
 ORDER BY i.supplied_at, i.id
