-- #719: the final answer of a turn has one definition, and nothing stands in for it.
--
-- memory.turn_answers fell back to an earlier request, to an agent's text and to everything said in the
-- turn. A turn that ended while the session still worked got a sentence from between two tool calls as
-- its answer.
--
--   memory.turn_closings   the last main request of a turn, its final answer, or why there is none
--   memory.turn_answers    only the final answer, in the shape it always had
--
-- A main request is the conversation's own: not a side request, not an agent's and not a session recap,
-- which Claude Code asks for by itself after the turn is over.
--
-- Codex names each message of a response: commentary while it works, final_answer at the end. One response
-- can hold both. The name is kept with the text, and commentary is never part of the final answer.
SET LOCAL lock_timeout = '2s';

ALTER TABLE responses.stream_blocks ADD COLUMN phase text;

COMMENT ON COLUMN responses.stream_blocks.phase IS
'What the model called this message when it sent it: commentary, final_answer or a later name. NULL when it named none, as Claude does.';

CREATE FUNCTION memory.turn_closings(turn_ids bigint[])
RETURNS TABLE (turn_id bigint, request_id bigint, stop_reason text, answer text, missing text, last_words text)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
WITH main AS MATERIALIZED (
    SELECT r.operator_turn_id AS turn_id, r.id AS request_id
      FROM requests.requests r
      JOIN requests.turn_origins o ON o.id = r.turn_origin_id AND o.code IN ('primary', 'primary_first')
     WHERE r.operator_turn_id = ANY(turn_ids)
       AND r.claude_code_agent_id IS NULL
       AND NOT EXISTS (
           SELECT 1
             FROM prompt_kinds.classifications c
             JOIN prompt_kinds.kinds k ON k.id = c.kind_id AND k.code = 'session-recap'
            WHERE c.request_id = r.id)
), last AS (
    SELECT m.turn_id, max(m.request_id) AS request_id FROM main m GROUP BY m.turn_id
), stopped AS (
    SELECT DISTINCT ON (l.turn_id) l.turn_id, l.request_id, w.code AS stop_reason,
           coalesce(p.stream_blocks_gapped, false) AS has_gaps
      FROM last l
      LEFT JOIN responses.responses p ON p.request_id = l.request_id
      LEFT JOIN responses.stop_reasons w ON w.id = p.stop_reason_id
     ORDER BY l.turn_id, p.id DESC NULLS LAST
), answered AS (
    SELECT s.turn_id,
           coalesce(string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) FILTER (WHERE b.phase = 'final_answer'),
                    string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) FILTER (WHERE b.phase IS NULL)) AS answer
      FROM stopped s
      JOIN responses.stream_blocks b ON b.request_id = s.request_id
      JOIN responses.stream_block_types bt ON bt.id = b.block_type_id AND bt.code = 'text'
     WHERE s.stop_reason IN ('end_turn', 'stop_sequence', 'max_tokens', 'refusal')
       AND NOT s.has_gaps
       AND b.content ~ '\S'
     GROUP BY s.turn_id
), unanswered AS (
    SELECT DISTINCT ON (m.turn_id) m.turn_id,
           string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) AS last_words
      FROM main m
      JOIN responses.stream_blocks b ON b.request_id = m.request_id
      JOIN responses.stream_block_types bt ON bt.id = b.block_type_id AND bt.code = 'text'
     WHERE m.turn_id NOT IN (SELECT a.turn_id FROM answered a WHERE a.answer IS NOT NULL)
       AND b.content ~ '\S'
     GROUP BY m.turn_id, m.request_id
     ORDER BY m.turn_id, m.request_id DESC
)
SELECT t.id, s.request_id, s.stop_reason, a.answer,
       CASE WHEN a.answer IS NOT NULL THEN NULL
            WHEN s.request_id IS NULL THEN 'no_request'
            WHEN s.stop_reason IS NULL OR s.has_gaps THEN 'cut_off'
            WHEN s.stop_reason IN ('end_turn', 'stop_sequence', 'max_tokens', 'refusal') THEN 'said_nothing'
            ELSE 'still_working' END,
       u.last_words
  FROM memory.operator_turns t
  LEFT JOIN stopped s ON s.turn_id = t.id
  LEFT JOIN answered a ON a.turn_id = t.id
  LEFT JOIN unanswered u ON u.turn_id = t.id
 WHERE t.id = ANY(turn_ids)
$$;

COMMENT ON FUNCTION memory.turn_closings(bigint[]) IS
'How these turns ended, one row each. request_id is the last main request; answer is what it said, when the session stopped there; a message the model called commentary is no part of it. Otherwise answer is NULL and missing says why: no_request, cut_off (no whole answer was captured), still_working (it went on with a tool) or said_nothing. last_words is then what the session last said. It is never the final answer; show it only under a name that says so.';

CREATE OR REPLACE FUNCTION memory.turn_answers(turn_ids bigint[])
RETURNS TABLE (turn_id bigint, answer text)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT c.turn_id, c.answer FROM memory.turn_closings(turn_ids) c
$$;

COMMENT ON FUNCTION memory.turn_answers(bigint[]) IS
'The final answer of these turns, NULL when there is none. Nothing stands in for it: no earlier request, no agent, no text from between two tool calls. memory.turn_closings says why an answer is missing.';

COMMENT ON COLUMN memory.turn_facts.stop_request_id IS
'The request that gave the turn''s final answer, as memory.turn_closings names it. NULL when the turn has none.';
COMMENT ON COLUMN memory.turn_facts.stop_reason IS
'Why the turn''s last main request stopped; aborted when it was cut off while it answered.';
