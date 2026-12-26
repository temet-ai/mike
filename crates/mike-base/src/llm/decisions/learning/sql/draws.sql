SELECT o.first_asked_at AS asked_at,
       CASE WHEN b.answered_at IS NULL THEN 'not_answered'
            WHEN b.answer = 'unsure' THEN 'unsure'
            WHEN decisions.blind_proof_stands(b.proof) THEN 'answered'
            ELSE 'taken_back' END AS state
  FROM decisions.blind_checks b
  JOIN decisions.items i ON i.id = b.item_id
  JOIN decisions.opportunities o ON o.id = i.opportunity_id
 WHERE o.point = $1 AND o.variant = $2 AND i.axis = $3 AND b.is_uniform
