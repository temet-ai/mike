-- A turn's stored text ran every text block of the turn together with nothing between them
-- (#879). The blocks now stand a blank line apart, and what counts as a turn's text is said
-- once, here:
--
--   memory.turn_text_blocks   the text blocks of a turn, side requests included and marked
--   memory.turn_texts         everything the conversation said in the turn; what is stored
--   memory.turn_answers       only the closing answer
--
-- Turns stored before this keep their text until something rewrites it, and are not touched here.

CREATE FUNCTION memory.turn_text_blocks(turn_ids bigint[])
RETURNS TABLE (turn_id bigint, request_id bigint, seq_ord integer, origin text, by_agent boolean, content text)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT r.operator_turn_id, r.id, b.seq_ord, o.code,
       o.code IN ('subagent', 'workflow_subagent') OR r.claude_code_agent_id IS NOT NULL,
       b.content
  FROM requests.requests r
  JOIN requests.turn_origins o ON o.id = r.turn_origin_id
  JOIN responses.stream_blocks b ON b.request_id = r.id
  JOIN responses.stream_block_types bt ON bt.id = b.block_type_id
 WHERE r.operator_turn_id = ANY(turn_ids)
   AND bt.code = 'text'
   AND b.content ~ '\S'
$$;

COMMENT ON FUNCTION memory.turn_text_blocks(bigint[]) IS
'The text blocks of these turns, blank ones left out. origin says whose request a block came from (a side request ends in _sidecar); by_agent marks a request one of the session''s agents made.';

CREATE FUNCTION memory.turn_texts(turn_ids bigint[])
RETURNS TABLE (turn_id bigint, content text)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT b.turn_id, string_agg(b.content, E'\n\n' ORDER BY b.request_id, b.seq_ord)
  FROM memory.turn_text_blocks(turn_ids) b
 WHERE b.origin NOT LIKE '%sidecar'
 GROUP BY b.turn_id
$$;

COMMENT ON FUNCTION memory.turn_texts(bigint[]) IS
'Everything the conversation said in these turns, its blocks a blank line apart, without side requests. operator_turns.final_assistant_text stores this. A turn in which nothing was said has no row.';

CREATE FUNCTION memory.turn_answers(turn_ids bigint[])
RETURNS TABLE (turn_id bigint, answer text)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT t.id, coalesce(closing.answer, t.final_assistant_text)
  FROM memory.operator_turns t
  LEFT JOIN (
      SELECT DISTINCT ON (b.turn_id) b.turn_id,
             string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) AS answer
        FROM memory.turn_text_blocks(turn_ids) b
       WHERE b.origin NOT LIKE '%sidecar'
       GROUP BY b.turn_id, b.by_agent, b.request_id
       ORDER BY b.turn_id, b.by_agent, b.request_id DESC
  ) closing ON closing.turn_id = t.id
 WHERE t.id = ANY(turn_ids)
$$;

COMMENT ON FUNCTION memory.turn_answers(bigint[]) IS
'The closing answer of these turns: the text of the last request that said something, its blocks a blank line apart. Side requests are left out, and an agent''s request answers only when the session itself said nothing. A turn whose blocks were not captured answers with its stored text.';

COMMENT ON COLUMN memory.operator_turns.final_assistant_text IS
'Everything the conversation said in the turn, as memory.turn_texts puts it together. For the closing answer alone read memory.turn_answers.';
COMMENT ON COLUMN memory.turn_facts.text_chars IS
'Characters in the stored final_assistant_text. In rows built before blocks were kept apart, side requests'' text counted too.';
COMMENT ON COLUMN memory.turn_facts.text_cut_at IS
'Character offset in final_assistant_text just after the last text block that is not a side request''s.';
COMMENT ON COLUMN memory.turn_facts.text_spans IS
'Runs of consecutive text blocks from one origin, in the order they were said: origin, start, end, first_request_id, last_request_id; offsets in characters into final_assistant_text. A blank line stands between two runs. A side request''s run has no text there, so it starts where it ends.';

CREATE OR REPLACE FUNCTION memory.refresh_inherited_turns(turn_ids bigint[])
RETURNS void LANGUAGE sql AS $$
WITH members AS MATERIALIZED (
    SELECT id, operator_turn_id AS turn_id FROM requests.requests
    WHERE operator_turn_id = ANY(turn_ids)
), tool_totals AS (
    SELECT r.turn_id, count(*) AS calls,
           array_agg(DISTINCT u.tool_name ORDER BY u.tool_name) FILTER (WHERE u.tool_name IS NOT NULL) AS tools,
           array_agg(DISTINCT u.file_path ORDER BY u.file_path) FILTER (WHERE u.file_path IS NOT NULL) AS files,
           array_agg(DISTINCT (u.input->>'skill') ORDER BY (u.input->>'skill'))
               FILTER (WHERE u.tool_name = 'Skill' AND u.input->>'skill' IS NOT NULL) AS skills
    FROM members r JOIN tools.uses u ON u.request_id = r.id GROUP BY r.turn_id
), errors AS (
    SELECT r.turn_id, count(DISTINCT u.id) AS errors
    FROM members r JOIN tools.uses u ON u.request_id = r.id
    JOIN tools.results result ON result.tool_use_id = u.id AND result.is_error GROUP BY r.turn_id
), dispatches AS (
    SELECT r.turn_id, array_agg(DISTINCT a.name ORDER BY a.name) AS agents
    FROM members r JOIN tools.uses u ON u.request_id = r.id
    JOIN agents.dispatches d ON d.tool_use_id = u.id
    JOIN agents.agents a ON a.id = d.agent_id GROUP BY r.turn_id
), findings AS (
    SELECT r.turn_id, count(*) AS findings FROM members r
    JOIN requests.diagnostics d ON d.request_id = r.id AND d.analyzer = 'weasel'
    GROUP BY r.turn_id
), tokens AS (
    SELECT r.turn_id, sum(resp.input_tokens) AS input_tokens, sum(resp.output_tokens) AS output_tokens
    FROM members r JOIN responses.responses resp ON resp.request_id = r.id GROUP BY r.turn_id
), written AS (
    UPDATE memory.operator_turns t SET
        tool_call_count = coalesce(u.calls, 0), tool_error_count = coalesce(e.errors, 0),
        tools_used = coalesce(u.tools, '{}'), files_touched = coalesce(u.files, '{}'),
        skills_used = coalesce(u.skills, '{}'), agents_dispatched = coalesce(d.agents, '{}'),
        weasel_findings_count = coalesce(f.findings, 0),
        total_input_tokens = coalesce(tok.input_tokens, 0), total_output_tokens = coalesce(tok.output_tokens, 0),
        final_assistant_text = texts.content
    FROM unnest(turn_ids) ids(id)
    LEFT JOIN tool_totals u ON u.turn_id = ids.id
    LEFT JOIN errors e ON e.turn_id = ids.id
    LEFT JOIN dispatches d ON d.turn_id = ids.id
    LEFT JOIN findings f ON f.turn_id = ids.id
    LEFT JOIN tokens tok ON tok.turn_id = ids.id
    LEFT JOIN memory.turn_texts(turn_ids) texts ON texts.turn_id = ids.id
    WHERE t.id = ids.id
    RETURNING t.id, old.final_assistant_text IS DISTINCT FROM new.final_assistant_text AS reworded
)
UPDATE memory.turn_facts f SET max_request_id = 0
  FROM written w
 WHERE w.reworded AND f.operator_turn_id = w.id;
$$;

COMMENT ON FUNCTION memory.refresh_inherited_turns(bigint[]) IS
'Rebuilds what these turns add up to from their requests. Where that changes the text, the turn''s facts hold positions in the old one, so max_request_id is set to 0 and the facts builder builds them again.';

CREATE OR REPLACE VIEW mike.operator_turn_text_v AS
SELECT ot.id AS turn_id,
       COALESCE(ot.user_prompt, sr.last_user_message) AS user_prompt,
       CASE WHEN ot.closed_at IS NOT NULL THEN ot.final_assistant_text
            ELSE atx.final_assistant_text END AS final_assistant_text
  FROM memory.operator_turns ot
  LEFT JOIN requests.requests sr ON sr.id = ot.start_request_id AND ot.user_prompt IS NULL
  LEFT JOIN LATERAL (
      SELECT x.content AS final_assistant_text
        FROM memory.turn_texts(ARRAY[ot.id]) x
       WHERE ot.closed_at IS NULL
  ) atx ON true;
