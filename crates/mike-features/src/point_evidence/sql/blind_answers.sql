SELECT b.id AS check_id, decisions.blind_source(b.is_uniform) AS source,
       d.point, d.variant, d.axis, d.question_key, d.item_key,
       CASE WHEN f.run_id IS NOT NULL THEN 'fleet:' || f.run_id
            ELSE COALESCE(decisions.learning_group(d.session_id), d.group_key) END AS group_key,
       d.session_id, d.decided_at, b.answered_at, b.answer,
       decisions.acted_on(d.question, d.effective) AS incumbent, d.features
  FROM decisions.blind_checks b
  JOIN decisions.blind_observations o ON o.check_id = b.id AND o.stands
  JOIN decisions.decided_items d ON d.item_id = b.item_id
  LEFT JOIN launch.fleets f ON f.id = d.fleet_run_id
 WHERE d.decided_at >= $1
   AND (d.point <> 'semantic_tag' OR decisions.is_typed_correction(d.item_key))
 ORDER BY b.id
