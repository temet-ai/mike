-- #714: a small share of the lessons Jev holds goes out anyway, so that the holds can be scored.
SET LOCAL lock_timeout = '5s';

COMMENT ON COLUMN memory.supplied_items.chance IS
    'Probability that a request like this one is given the item: 1 for a lesson Jev kept, the let-through share for a lesson Jev held that went out anyway, the keeper arm share for a card.';

CREATE OR REPLACE VIEW decisions.let_through_lessons AS
SELECT i.id AS supplied_item_id, i.session_id, i.lesson_id, i.supplied_at, i.chance,
       coalesce(v.hand_verdict, v.verdict) AS verdict,
       coalesce(v.hand_verdict, v.verdict) <> 'used' AS hold_was_right,
       CASE WHEN v.supplied_item_id IS NOT NULL
            THEN decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL) END AS writer
  FROM memory.supplied_items i
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
 WHERE i.item_kind = 'lesson' AND i.route <> 'standing' AND i.chance < 1;

COMMENT ON VIEW decisions.let_through_lessons IS
    'The lessons Jev held at lesson_supply that went out anyway. Holding one was right when the session did not use it. verdict, hold_was_right and writer are NULL until it is judged.';
