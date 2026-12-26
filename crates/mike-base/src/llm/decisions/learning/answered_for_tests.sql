WITH due AS (
    SELECT gen_random_uuid() AS id, gen_random_uuid() AS attempt, e.item_key, e.decided_at AS at
      FROM (SELECT DISTINCT ON (item_key) item_key, decided_at
              FROM decisions.learning_examples
             WHERE point = $1 AND variant = $2 AND axis = $3 AND incumbent IS NOT NULL
             ORDER BY item_key, id) e
    UNION ALL
    SELECT gen_random_uuid(), gen_random_uuid(), 'used:live', now()
), opportunities AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    SELECT id, $1, $2, item_key, item_key, 'eligible', at, at FROM due
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, $3, $3, item_key, 0, 'yes_no' FROM due
    RETURNING id, opportunity_id
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
    SELECT attempt, id, 'active', 'kept', 'answered', 'local/test', $4, at FROM due
)
INSERT INTO decisions.effects
       (attempt_id, item_id, opportunity_id, consumer, action, status, decided_at)
SELECT due.attempt, items.id, due.id, 'caller', 'none', 'no_action', due.at
  FROM due JOIN items ON items.opportunity_id = due.id
