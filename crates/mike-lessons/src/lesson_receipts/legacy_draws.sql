-- The draws made before supplies carried the attempt that sent them, taken from the decision records
-- once. What came of them is not known, because nothing but time tied them to a supply.
INSERT INTO decisions.lesson_draws (lesson_id, session_id, record_id, stage, chance, drawn, drawn_at)
SELECT l.id, r.session_id, r.id, 'legacy',
       (r.composed -> 'verdict' ->> 'let_through_chance')::float8, true, r.created_at
  FROM decisions.records r
  JOIN decisions.lesson_receipt_sources s
    ON s.source = 'lesson_action_v1' AND r.created_at < s.installed_at
 CROSS JOIN LATERAL jsonb_array_elements_text(
       CASE WHEN jsonb_typeof(r.composed -> 'verdict' -> 'let_through') = 'array'
            THEN r.composed -> 'verdict' -> 'let_through' ELSE '[]'::jsonb END) drawn (lesson_id)
  JOIN memory.lessons l ON l.id = drawn.lesson_id::bigint
 WHERE r.point = 'lesson_supply'
   AND r.created_at >= $1::timestamptz
   AND r.session_id IS NOT NULL
   AND (r.composed -> 'verdict' ->> 'let_through_chance')::float8 > 0
   AND (r.composed -> 'verdict' ->> 'let_through_chance')::float8 < 1
   AND NOT EXISTS (SELECT 1 FROM decisions.lesson_draws WHERE stage = 'legacy')
