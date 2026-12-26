SELECT i.item_key, w.answer, min(used.acted_on) AS acted_on
  FROM decisions.attempt_answers w
  JOIN decisions.items i ON i.id = w.item_id
  JOIN decisions.opportunities o ON o.id = w.opportunity_id
  JOIN decisions.attempts a ON a.id = w.attempt_id
  LEFT JOIN decisions.snapshots n ON n.opportunity_id = o.id
  LEFT JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
 CROSS JOIN LATERAL (
       SELECT decisions.acted_on(coalesce(n.questions, r.questions) -> i.question_key, e.effective) AS acted_on
         FROM decisions.effects e
        WHERE e.attempt_id = w.attempt_id AND e.item_id = w.item_id
          AND e.status IN ('delivered', 'no_action')
          AND (e.overridden_by IS NULL OR e.overridden_by IN ('operator', 'review_label'))) used
 WHERE w.artifact_id = $1
   AND w.method = 'learned'
   AND w.decides
   AND w.answer IS NOT NULL
   AND i.axis = $4
   AND o.point = $2
   AND o.variant = $3
   AND o.mode = 'on'
   AND o.origin = 'live'
   AND a.role = 'active'
   AND EXISTS (SELECT 1 FROM decisions.learning_examples known
                WHERE known.point = $2 AND known.variant = $3 AND known.axis = $4
                  AND known.item_key = i.item_key)
 GROUP BY a.id, i.id, i.item_key, w.answer, a.asked_at
HAVING $5 OR bool_or(used.acted_on IS NULL OR used.acted_on = w.answer)
 ORDER BY i.item_key, a.asked_at, a.id
