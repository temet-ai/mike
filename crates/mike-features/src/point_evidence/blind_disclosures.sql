WITH others AS (
    UPDATE decisions.items
       SET item_key = 'request:' || (id - 12),
           axis = CASE WHEN id = 52 THEN 'another_axis' ELSE axis END
     WHERE id BETWEEN 51 AND 54
    RETURNING id, opportunity_id
), other_point AS (
    UPDATE decisions.opportunities o
       SET point = 'turn_judge'
      FROM others i
     WHERE i.id = 53 AND o.id = i.opportunity_id
), uncertain AS (
    UPDATE decisions.attempt_answers SET probability = 0.55 WHERE item_id BETWEEN 39 AND 42
)
INSERT INTO decisions.answers_shown (item_id, shown_at)
SELECT id, CASE WHEN id = 54 THEN now() + interval '1 hour' ELSE now() END
  FROM others
