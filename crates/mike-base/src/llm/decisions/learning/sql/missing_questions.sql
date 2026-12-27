-- Rebuild only a recently measured choice or score whose text is on loan
-- and whose options would otherwise be lost. Recheck eligibility in population.
SELECT DISTINCT e.id
  FROM decisions.opportunities o
  JOIN decisions.items i ON i.opportunity_id = o.id
  JOIN decisions.learning_evidence e ON e.point = o.point AND e.variant = o.variant
                                   AND e.axis = i.axis AND e.item_key = i.item_key
  JOIN decisions.learning_sources s ON s.point = e.point AND s.axis IN (e.axis, '*')
                                   AND s.source = e.source AND s.writer = e.writer
                                   AND s.measured_outcome_version = e.source_version
 WHERE o.point = $1 AND o.variant = $2 AND i.axis = $3
   AND o.first_asked_at BETWEEN $4 AND $5
   AND o.origin = 'live' AND o.mode = 'on' AND o.eligibility = 'eligible'
   AND i.left_out_by IS NULL AND i.target_type IN ('choice', 'score')
   AND e.ask IS NULL AND e.ask_digest IS NOT NULL AND e.role = 'fit'
   AND e.known_at <= $5
 ORDER BY e.id DESC
 LIMIT 800
