-- The supply that followed a decision to let a held lesson through takes the share as its chance.
WITH let_through AS (
    SELECT r.id AS record_id, r.session_id, r.created_at, l.id::bigint AS lesson_id,
           (r.composed -> 'verdict' ->> 'let_through_chance')::float8 AS chance
      FROM decisions.records r
     CROSS JOIN LATERAL jsonb_array_elements_text(r.composed -> 'verdict' -> 'let_through') l(id)
     WHERE r.point = 'lesson_supply'
       AND r.created_at >= now() - interval '2 days'
       AND r.session_id IS NOT NULL
       AND jsonb_typeof(r.composed -> 'verdict' -> 'let_through') = 'array'
),
followed AS (
    SELECT DISTINCT ON (t.record_id, t.lesson_id) i.id, t.chance
      FROM let_through t
      JOIN memory.supplied_items i
        ON i.session_id = t.session_id
       AND i.lesson_id = t.lesson_id
       AND i.item_kind = 'lesson'
       AND i.route <> 'standing'
       AND i.supplied_at >= t.created_at
       AND i.supplied_at < t.created_at + interval '30 minutes'
     ORDER BY t.record_id, t.lesson_id, i.supplied_at, i.id
)
UPDATE memory.supplied_items i
   SET chance = f.chance
  FROM followed f
 WHERE i.id = f.id AND i.chance = 1
