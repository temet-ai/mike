SELECT DISTINCT ON (o.point, o.variant, i.axis, i.item_key)
       o.point, o.variant, i.axis, i.item_key,
       e.effective #>> '{}' AS answer, o.first_asked_at AS asked_at
  FROM decisions.opportunities o
  JOIN decisions.items i ON i.opportunity_id = o.id AND i.left_out_by IS NULL
  JOIN decisions.attempts a
    ON a.opportunity_id = o.id AND a.role = 'active' AND a.outcome = 'answered'
  JOIN decisions.effects e ON e.attempt_id = a.id AND e.item_id = i.id
 WHERE o.session_id = ANY($1)
   AND (o.operator_turn_id = ANY($2) OR o.request_id = ANY($3))
   AND o.point IN ('turn_judge', 'correction_classifier')
   AND o.mode = 'on' AND o.origin = 'live' AND o.eligibility = 'eligible'
   AND jsonb_typeof(e.effective) IN ('string', 'boolean')
   AND e.status IN ('delivered', 'no_action')
   AND (e.overridden_by IS NULL OR e.overridden_by IN ('operator', 'review_label'))
 ORDER BY o.point, o.variant, i.axis, i.item_key, o.first_asked_at DESC, a.asked_at DESC, e.id DESC
