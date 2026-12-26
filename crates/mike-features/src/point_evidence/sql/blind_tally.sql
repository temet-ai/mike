WITH checked AS (
        SELECT o.point, b.answer, b.answered_at IS NOT NULL AND decisions.blind_proof_stands(b.proof) AS is_answered
          FROM decisions.blind_checks b
          JOIN decisions.items i ON i.id = b.item_id
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
    ), asked AS (
        SELECT DISTINCT point FROM decisions.learning_sources WHERE source = 'blind_check' AND role = 'fit'
    )
SELECT a.point, count(c.point) AS drawn,
       count(*) FILTER (WHERE c.is_answered AND c.answer <> 'unsure') AS answered,
       count(*) FILTER (WHERE c.is_answered AND c.answer = 'unsure') AS unsure
  FROM asked a
  LEFT JOIN checked c ON c.point = a.point
 GROUP BY a.point
 ORDER BY a.point
