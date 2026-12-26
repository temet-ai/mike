-- #719: a label can quote the turn it is about: in its evidence and note, in what each labeller wrote
-- (provenance), and in the judge's rationale it was shown (verdict_snapshot). When the turn, or the turn
-- that holds the reply to it, was left out later, those words were still served.
--
-- Nothing is deleted. The label stays and counts as before. Only its words are no longer handed on.
--
--   eval.left_out_labels_v   the labels that can hold words of something left out now
SET LOCAL lock_timeout = '2s';

CREATE VIEW eval.left_out_labels_v AS
SELECT l.id
  FROM eval.population_exclusions x
  JOIN eval.labels l ON l.session_id = x.session_id
 WHERE x.withdrawn_at IS NULL
   AND (x.operator_turn_id IS NULL OR x.operator_turn_id = l.operator_turn_id)
UNION ALL
SELECT l.id
  FROM eval.population_exclusions x
  JOIN eval.labels l ON l.session_id = x.session_id
  JOIN memory.turn_facts f ON f.operator_turn_id = l.operator_turn_id
  LEFT JOIN requests.requests r ON r.id = f.next_genuine_request_id
 WHERE x.withdrawn_at IS NULL
   AND x.operator_turn_id IN (f.next_genuine_turn_id, r.operator_turn_id);

COMMENT ON VIEW eval.left_out_labels_v IS
'The labels about a turn that eval.population_exclusions leaves out now, or whose reply is in such a turn. A label can come more than once. Ask this before the words of a label are shown or exported.';

COMMENT ON VIEW memory.left_out_verdicts_v IS
'The verdicts made from words of a turn, or of a reply to it, that eval.population_exclusions leaves out now. A verdict can come more than once. Ask this before the words of a verdict are shown, exported or used: its input_text, rationale, unmet_ask and search_tsv.';
