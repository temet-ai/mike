-- All checks of one point share one list of answers that have been shown.
-- The project list discloses a pair even without a display of its decision.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE VIEW decisions.visible_answers AS
SELECT o.point, i.axis, i.item_key, a.shown_at
  FROM decisions.answers_shown a
  JOIN decisions.items i ON i.id = a.item_id
  JOIN decisions.opportunities o ON o.id = i.opportunity_id
UNION ALL
SELECT 'project_merge', NULL, p.pair_key, p.shown_at FROM projects.pairs_shown p;

COMMENT ON VIEW decisions.visible_answers IS
    'An answer shown on the Decisions page or a pair disclosed by the project list. A NULL axis covers every question about that pair.';

CREATE OR REPLACE FUNCTION decisions.answer_was_shown(of_item bigint, until timestamptz)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.items i
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
          JOIN decisions.visible_answers a ON a.point = o.point AND a.item_key = i.item_key
                                           AND (a.axis IS NULL OR a.axis = i.axis)
         WHERE i.id = of_item AND a.shown_at <= until)
$$;

COMMENT ON FUNCTION decisions.answer_was_shown(bigint, timestamptz) IS
    'Whether mike''s answer about this thing had been shown by then, in this decision or in another one that asked the same: on the Decisions page, or for two projects in the list of suggestions (projects.pairs_shown).';
