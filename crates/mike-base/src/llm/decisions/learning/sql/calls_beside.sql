SELECT e.id, coalesce(p.answers, kept.answers) AS answers,
       CASE WHEN p.answers IS NULL THEN coalesce(call.ask, e.ask) ELSE coalesce(e.ask, call.ask) END
           || jsonb_build_object('composed', CASE WHEN p.answers IS NULL THEN kept.composed END) AS ask
  FROM decisions.learning_evidence e
  LEFT JOIN decisions.learning_replays p ON p.example_id = e.id AND p.model = $5
  LEFT JOIN LATERAL (
        SELECT r.answers, r.composed
          FROM decisions.items i
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
          JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
                                   AND a.outcome IN ('answered', 'partly_answered')
          JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
         WHERE i.item_key = e.item_key AND i.axis = e.axis AND o.point = e.point AND o.variant = e.variant
           AND (a.answerer_revision = $6 OR starts_with(a.answerer_revision, $6 || '+'))
         ORDER BY abs(extract(epoch FROM o.first_asked_at - e.decided_at)), i.id DESC, a.asked_at DESC, a.id
         LIMIT 1) kept ON p.answers IS NULL
 CROSS JOIN LATERAL (
        SELECT decisions.learning_call(e.point, e.variant, e.axis, e.item_key, e.decided_at, false) AS ask) call
 WHERE e.point = $1 AND e.variant = $2 AND e.axis = $3 AND e.id = ANY($4)
   AND coalesce(p.answers, kept.answers) IS NOT NULL
