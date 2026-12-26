-- #719: a verdict keeps the words the judge was given (memory.turn_verdicts.input_text) and what the judge
-- said about them. When the turn, or the message that answered it, was left out later, those words were
-- still served, searched and used as a correction.
--
-- Nothing is deleted. The verdict stays as the record of what was judged. It is only no longer handed on:
-- its input reads as NULL, and it is no correction, no unmet ask and no search result.
--
--   memory.left_out_verdicts_v   the verdicts that hold words of something left out now
SET LOCAL lock_timeout = '2s';

CREATE VIEW memory.left_out_verdicts_v AS
SELECT v.id
  FROM eval.population_exclusions x
  JOIN memory.turn_verdicts v ON v.session_id = x.session_id
 WHERE x.withdrawn_at IS NULL
   AND (x.operator_turn_id IS NULL OR x.operator_turn_id = v.operator_turn_id)
UNION ALL
SELECT v.id
  FROM eval.population_exclusions x
  JOIN memory.turn_verdicts v ON v.session_id = x.session_id
  JOIN requests.requests r ON r.id = v.next_genuine_request_id AND r.operator_turn_id = x.operator_turn_id
 WHERE x.withdrawn_at IS NULL;

COMMENT ON VIEW memory.left_out_verdicts_v IS
'The verdicts made from words of a turn, or of a reply to it, that eval.population_exclusions leaves out now. A verdict can come more than once. Ask this before the words of a verdict are shown, exported or used.';

COMMENT ON COLUMN memory.turn_verdicts.input_text IS
'The exact message the judge was given, whole. Read it together with memory.left_out_verdicts_v: for a verdict in there it is kept as a record and handed to nobody.';

CREATE OR REPLACE VIEW memory.live_corrections_v AS
SELECT v.id, v.operator_turn_id, v.next_genuine_request_id AS message_id, v.projected, v.created_at
  FROM memory.turn_verdicts v
  JOIN memory.turn_facts f ON f.operator_turn_id = v.operator_turn_id
                          AND f.next_genuine_request_id = v.next_genuine_request_id
 WHERE v.mode = 'live'
   AND v.reaction = 'corrected'
   AND NOT EXISTS (SELECT 1 FROM memory.reply_links_v k
                    WHERE k.message_id = v.next_genuine_request_id AND k.is_open)
   AND NOT EXISTS (SELECT 1 FROM memory.turn_verdicts n
                    WHERE n.operator_turn_id = v.operator_turn_id
                      AND n.mode = 'live'
                      AND n.reaction IS NOT NULL
                      AND n.next_genuine_request_id = v.next_genuine_request_id
                      AND n.id > v.id)
   AND NOT EXISTS (SELECT 1 FROM memory.left_out_verdicts_v o WHERE o.id = v.id);

COMMENT ON VIEW memory.live_corrections_v IS
'The corrections in force: the newest live verdict on a turn and its reply, when it says corrected, the reply is still the turn''s, the link between them is not open, and neither is left out. Read this, and not memory.turn_verdicts, to take a reply for a correction: a verdict stays when its message moves to another turn.';

CREATE OR REPLACE VIEW memory.live_turn_verdicts_v AS
SELECT v.id, v.operator_turn_id, v.session_id,
       CASE WHEN k.is_open AND v.reaction <> 'no_response' THEN 'unclear' ELSE v.reaction END AS reaction,
       v.unmet_ask, v.rationale, v.created_at, t.project_id, v.search_tsv
  FROM memory.turn_verdicts v
  JOIN memory.operator_turns t ON t.id = v.operator_turn_id
  LEFT JOIN memory.reply_links_v k ON k.message_id = v.next_genuine_request_id
 WHERE v.mode = 'live'
   AND NOT EXISTS (SELECT 1 FROM memory.turn_verdicts n
                    WHERE n.operator_turn_id = v.operator_turn_id
                      AND n.mode = 'live'
                      AND (n.created_at, n.id) > (v.created_at, v.id))
   AND (k.message_id IS NULL OR k.source = 'order' OR k.turn_id IS NOT DISTINCT FROM v.operator_turn_id)
   AND NOT EXISTS (SELECT 1 FROM memory.left_out_verdicts_v o WHERE o.id = v.id);
