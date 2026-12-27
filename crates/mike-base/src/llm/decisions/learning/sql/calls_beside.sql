SELECT e.id, coalesce(p.answers, kept.answers) AS answers,
       CASE WHEN p.answers IS NOT NULL THEN coalesce(e.ask, call.ask)
            WHEN call.ask ->> 'question_key' = kept.question_key
                 AND call.ask -> 'questions' <@ kept.questions
                 AND call.ask -> 'state' @> kept.state
                 AND kept.state @> ((call.ask -> 'state') - '_learning')
            THEN call.ask || jsonb_build_object('composed', kept.composed) END AS ask,
       p.answers IS NOT NULL AND e.ask IS NULL AND e.ask_digest IS NOT NULL AS has_only_a_digest
  FROM decisions.learning_evidence e
  LEFT JOIN decisions.learning_replays p ON p.example_id = e.id AND p.model = $5
  LEFT JOIN LATERAL (
        SELECT r.answers, r.composed, r.questions, i.question_key,
               coalesce(nullif(n.state, '{}'), r.state) AS state
          FROM decisions.items i
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
          JOIN decisions.snapshots n ON n.opportunity_id = o.id
          JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
                                   AND a.outcome IN ('answered', 'partly_answered')
          JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
         WHERE i.item_key = e.item_key AND i.axis = e.axis AND o.point = e.point AND o.variant = e.variant
           AND (a.answerer_revision = $6 OR starts_with(a.answerer_revision, $6 || '+'))
         ORDER BY abs(extract(epoch FROM o.first_asked_at - e.decided_at)), i.id DESC, a.asked_at DESC, a.id
         LIMIT 1) kept ON p.answers IS NULL
  LEFT JOIN LATERAL (
        SELECT decisions.learning_call(e.point, e.variant, e.axis, e.item_key, e.decided_at, false) AS ask
         WHERE p.answers IS NULL OR (e.ask IS NULL AND e.ask_digest IS NULL)
        OFFSET 0) call ON true
 WHERE e.point = $1 AND e.variant = $2 AND e.axis = $3 AND e.id = ANY($4)
   AND coalesce(p.answers, kept.answers) IS NOT NULL
