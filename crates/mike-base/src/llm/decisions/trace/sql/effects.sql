WITH given AS (
    SELECT e.*, t.opportunity_id
      FROM jsonb_to_recordset($1) AS e(
           attempt_id uuid, question_key text, consumer text, action text, effective jsonb,
           overridden_by text, chance double precision, position integer, destination text,
           status text, decided_at timestamptz)
      JOIN decisions.attempts t ON t.id = e.attempt_id
),
mine AS (
    SELECT t.id AS attempt_id, i.id AS item_id, i.question_key, i.left_out_by IS NULL AS asked,
           min(i.item_key) FILTER (WHERE i.left_out_by IS NULL) OVER (PARTITION BY t.id)
             = max(i.item_key) FILTER (WHERE i.left_out_by IS NULL) OVER (PARTITION BY t.id)
             AS about_one_thing
      FROM decisions.attempts t
      JOIN decisions.items i ON i.opportunity_id = t.opportunity_id
     WHERE t.id IN (SELECT g.attempt_id FROM given g)
),
placed AS (
    SELECT m.item_id, g.*
      FROM given g
      JOIN mine m ON m.attempt_id = g.attempt_id AND m.question_key = g.question_key
    UNION ALL
    SELECT m.item_id, g.*
      FROM given g
      JOIN mine m ON m.attempt_id = g.attempt_id AND m.asked AND m.about_one_thing
     WHERE g.question_key IS NULL
    UNION ALL
    SELECT NULL, g.*
      FROM given g
     WHERE g.question_key IS NULL
       AND NOT EXISTS (SELECT 1 FROM mine m
                        WHERE m.attempt_id = g.attempt_id AND m.asked AND m.about_one_thing)
)
INSERT INTO decisions.effects
       (attempt_id, item_id, opportunity_id, consumer, action, effective, overridden_by, chance, position,
        destination, status, decided_at)
SELECT DISTINCT ON (p.attempt_id, p.item_id, p.consumer, p.destination)
       p.attempt_id, p.item_id, p.opportunity_id, p.consumer, p.action, nullif(p.effective, 'null'::jsonb),
       p.overridden_by, p.chance, p.position, p.destination, p.status, p.decided_at
  FROM placed p
 ORDER BY p.attempt_id, p.item_id, p.consumer, p.destination, p.decided_at DESC
ON CONFLICT ON CONSTRAINT effects_one_per_destination DO UPDATE
   SET action = excluded.action, effective = excluded.effective,
       overridden_by = excluded.overridden_by, chance = excluded.chance,
       position = excluded.position, status = excluded.status, decided_at = excluded.decided_at
 WHERE effects.status IN ('intended', 'no_action')
