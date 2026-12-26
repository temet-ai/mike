-- #719: which turns may teach the turn judge is said once, and is asked again before every use.
--
-- The reader of turn examples looked back three days. A turn that was reclassified, excluded or erased
-- after that kept teaching, and its text stayed where it had been copied.
--
--   decisions.judged_turns_v              the turns whose outcome may teach
--   decisions.learning_judged_turn_stands whether one of them still may; every study, fit and replay asks
--
-- An example of a turn holds the turn's id and a digest of what was asked, and no text.
SET LOCAL lock_timeout = '2s';

CREATE VIEW decisions.judged_turns_v AS
SELECT t.id AS turn_id, t.session_id, t.closed_at
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.prompt_kind IN ('genuine', 'launcher')
  JOIN sessions.sessions s ON s.id = t.session_id AND s.kind IN ('interactive', 'stage', 'unknown')
  JOIN requests.requests r ON r.id = t.start_request_id AND r.claude_code_agent_id IS NULL
 WHERE t.closed_at IS NOT NULL
   AND decisions.learning_turn_stands(t.id);

COMMENT ON VIEW decisions.judged_turns_v IS
'The turns that may teach the turn judge: closed, opened by a person or by the program that runs the session, not by an agent, in a session of a kind that counts, and not excluded or erased (decisions.learning_turn_stands).';

CREATE OR REPLACE FUNCTION decisions.learning_judged_turn_stands(turn_id bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT EXISTS (SELECT 1 FROM decisions.judged_turns_v v WHERE v.turn_id = $1)
$$;

COMMENT ON FUNCTION decisions.learning_judged_turn_stands(bigint) IS
'Whether a turn may still teach the turn judge. False once it is reclassified, excluded or gone.';
