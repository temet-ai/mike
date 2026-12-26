-- #718: whether the operator corrected the work on what a supplied item covers.
--
-- A receipt is read from tool calls, which cannot show this. The operator can: a blind check on the question
-- next_message_corrects_memory asks him exactly that about one supplied item. His yes counts here only while
-- its proof stands and it is still about the same things. Both are looked at again on every read, and nothing
-- is copied, so an answer that falls takes its correction with it.
SET LOCAL lock_timeout = '2s';

CREATE VIEW decisions.corrected_supplies AS
WITH said AS (
    SELECT substring(i.item_key FROM '^supplied_item:([0-9]{1,18})$')::bigint AS supplied_item_id,
           coalesce(i.operator_turn_id, o.operator_turn_id) AS turn_id, n.sources,
           b.answer, b.proof, b.answered_at
      FROM decisions.blind_checks b
      JOIN decisions.items i ON i.id = b.item_id AND i.axis = 'next_message_corrects_memory'
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = 'supply_verdict'
                                    AND o.variant NOT LIKE 'supply_verdict_program%'
      JOIN decisions.snapshots n ON n.opportunity_id = o.id
     WHERE b.answer IN ('true', 'false')
)
SELECT s.id AS supplied_item_id, max(said.answered_at) AS corrected_at
  FROM said
  JOIN memory.supplied_items s ON s.id = said.supplied_item_id
  JOIN requests.requests r ON r.id = s.request_id AND r.operator_turn_id = said.turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id AND f.prompt_kind <> 'launcher'
  JOIN requests.requests next ON next.id = f.next_genuine_request_id
 WHERE said.sources @> jsonb_build_array(jsonb_build_object('kind', 'request', 'id', next.id::text))
   AND decisions.blind_proof_stands(said.proof)
 GROUP BY s.id
HAVING bool_and(said.answer = 'true');

COMMENT ON VIEW decisions.corrected_supplies IS
    'The supplied items on which the operator says that his next message corrected the work, and when he said so. Only a blind check whose proof stands now counts, about a turn that a person asked for, while the same message still answers that turn and neither turn is left out or gone. An item that is not here is not known to be corrected; it is not a no.';

CREATE OR REPLACE VIEW decisions.independent_supply_verdicts AS
SELECT g.supplied_item_id,
       CASE WHEN c.corrected_at IS NOT NULL AND g.verdict = 'used' THEN 'came_back'
            WHEN c.corrected_at IS NOT NULL AND g.verdict = 'ignored' THEN 'corrected_anyway'
            ELSE g.verdict END AS verdict,
       g.writer,
       CASE WHEN g.verdict IN ('used', 'ignored') THEN greatest(g.available_at, c.corrected_at)
            ELSE g.available_at END AS available_at
  FROM decisions.lesson_receipts g
  LEFT JOIN decisions.corrected_supplies c ON c.supplied_item_id = g.supplied_item_id
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = g.supplied_item_id
 WHERE g.verdict IS NOT NULL
   AND (v.hand_verdict IS NULL
        OR g.verdict = CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                                           WHEN 'corrected_anyway' THEN 'ignored'
                                           ELSE v.hand_verdict END);

COMMENT ON VIEW decisions.independent_supply_verdicts IS
    'The supplies that a receipt settled, one row each: no model''s verdict and no check by hand. A receipt that a check by hand contradicts is left out. came_back and corrected_anyway are a receipt of used or ignored with a correction in decisions.corrected_supplies, and are available from the later of the two. A supply that is not here is not known; it is not a no.';
