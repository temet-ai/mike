-- #718: the fit that chooses lessons can train on what sessions read about lessons that mike kept back.
--
-- A receipt says whether a lesson came up only where a tool call can show it, which few lessons allow. A session can
-- read the closed turn and say it. Its reading is a source of decisions.learning_evidence already
-- (session_observation_v1). This view says which of those readings may stand in for a missing receipt.
SET LOCAL lock_timeout = '2s';

CREATE VIEW decisions.lesson_readings AS
WITH standing AS MATERIALIZED (
    SELECT i.id AS item_id, i.opportunity_id, i.question_key, e.target = 'true' AS says, e.known_at, e.revision
      FROM decisions.learning_evidence e
      JOIN decisions.items i
        ON i.id = CASE WHEN e.source_key ~ '^item:[0-9]{1,18}$' THEN split_part(e.source_key, ':', 2)::bigint END
       AND i.item_key = e.item_key AND i.axis = e.axis AND i.left_out_by IS NULL
      JOIN decisions.opportunities o
        ON o.id = i.opportunity_id AND o.point = e.point AND o.variant = e.variant AND o.first_asked_at = e.decided_at
     WHERE e.point = 'lesson_supply' AND e.source = 'session_observation_v1'
       AND e.axis IN ('lesson_*', 'situation_*') AND e.target IN ('true', 'false')
       AND decisions.learning_example_stands(e.id)
), open AS MATERIALIZED (
    SELECT s.*, g.session_id
      FROM standing s
      JOIN decisions.lesson_candidate_receipts g
        ON g.item_id = s.item_id AND g.applicable IS NULL
       AND g.unsettled IN ('no_checkable_action', 'opportunity_unclear')
     WHERE s.question_key ~ '^lesson_[0-9]{1,18}$'
), holds AS MATERIALIZED (
    SELECT h.*, true AS is_live
      FROM decisions.lesson_holds h
     WHERE h.session_id IN (SELECT o.session_id FROM open o)
     UNION ALL
    SELECT h.*, false
      FROM decisions.past_lesson_holds h
     WHERE h.session_id IN (SELECT o.session_id FROM open o)
), about AS MATERIALIZED (
    SELECT h.*, o.says, o.known_at, o.revision
      FROM open o
      JOIN holds h ON h.item_id = o.item_id
)
SELECT a.item_id, a.is_live, a.question_key, a.opportunity_id, a.attempt_id, a.session_id, a.turn_id, a.request_id,
       a.agent, a.lesson_id, a.lesson_revision, a.asked_at, a.says AS about_the_work, situation.id IS NOT NULL AS asked_situation, comes.says AS comes_up,
       greatest(a.known_at, comes.known_at) AS known_at, greatest(a.revision, comes.revision) AS revision
  FROM about a
  LEFT JOIN decisions.items situation
    ON situation.opportunity_id = a.opportunity_id
   AND situation.question_key = 'situation_' || a.lesson_id
  LEFT JOIN standing comes ON comes.item_id = situation.id
 WHERE NOT EXISTS (
       SELECT 1
         FROM holds b
         JOIN decisions.lesson_candidate_receipts g ON g.item_id = b.item_id
        WHERE (b.session_id, b.turn_id, b.lesson_id) = (a.session_id, a.turn_id, a.lesson_id)
          AND b.agent IS NOT DISTINCT FROM a.agent
          AND (g.applicable IS NOT NULL OR (b.asked_at, b.item_id) < (a.asked_at, a.item_id)));

COMMENT ON VIEW decisions.lesson_readings IS
    'What sessions read about a lesson that mike kept back, where no receipt can say it. One row per item of decisions.lesson_holds or decisions.past_lesson_holds. Only a reading that is in decisions.learning_evidence and whose origins still say the same, and only where the receipt of the item was read and left open. As soon as any receipt of the same lesson in the same turn has an answer, that answer stands and the reading is not here. A lesson counts once for a turn, with its first decision. It may train the fit that chooses lessons and proves nothing. The columns of the hold are here as well: joining the view to those two views again makes them run once per row.';
COMMENT ON COLUMN decisions.lesson_readings.is_live IS
    'true: the item is in decisions.lesson_holds. false: it is in decisions.past_lesson_holds.';
COMMENT ON COLUMN decisions.lesson_readings.about_the_work IS
    'The answer to lesson_*: whether the lesson is about the work. It does not say that the situation of the lesson came up.';
COMMENT ON COLUMN decisions.lesson_readings.comes_up IS
    'The answer to situation_* of the same decision. NULL: nobody read it. asked_situation says whether mike asked it. A lesson for one situation applied only if both were read and this one is true.';
