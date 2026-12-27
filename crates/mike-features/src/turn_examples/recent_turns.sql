WITH RECURSIVE looked_at AS MATERIALIZED (
    SELECT t.id
      FROM memory.operator_turns t
     WHERE t.closed_at >= $1 AND t.id > $2
     UNION
    SELECT o.operator_turn_id
      FROM decisions.opportunities o
     WHERE o.point IN ('turn_judge', 'correction_classifier')
       AND o.first_asked_at >= $1
       AND o.origin = 'live' AND o.eligibility = 'eligible'
       AND o.operator_turn_id > $2
     ORDER BY id
     LIMIT $3
