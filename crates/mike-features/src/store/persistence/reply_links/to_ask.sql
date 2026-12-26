SELECT k.message_id, k.session_id, k.later_turn_id, k.earlier_turn_id, k.read_as,
       k.is_quoted, k.open_because, k.seconds_after, k.fitted_as, k.asked_at IS NOT NULL AS is_asked,
       t.user_prompt AS text
  FROM memory.reply_links k
  JOIN memory.operator_turns t ON t.start_request_id = k.message_id AND t.opened_by = 'operator'
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.prompt_kind = 'genuine'
 WHERE k.read_at >= $1
   AND k.later_turn_id IS NOT NULL
   AND k.earlier_turn_id IS NOT NULL
   AND k.said_as IS NULL
   AND (k.asked_at IS NULL OR k.open_because IS NOT NULL)
   AND NOT EXISTS (
         SELECT 1
           FROM eval.population_exclusions x
          WHERE x.session_id = k.session_id
            AND x.withdrawn_at IS NULL
            AND (x.operator_turn_id IS NULL
                 OR x.operator_turn_id IN (t.id, k.later_turn_id, k.earlier_turn_id)))
 ORDER BY k.asked_at IS NOT NULL, k.message_id DESC
 LIMIT $2
