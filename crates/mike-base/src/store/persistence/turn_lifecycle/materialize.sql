WITH members AS MATERIALIZED (
    SELECT r.id, o.code NOT LIKE '%sidecar' AS conversation
      FROM memory.operator_turns t
      JOIN requests.requests r ON r.operator_turn_id = t.id
      JOIN requests.turn_origins o ON o.id = r.turn_origin_id
     WHERE t.id = $1
       AND t.closed_at IS NOT NULL
), tool_totals AS (
    SELECT count(*) AS calls,
           array_agg(DISTINCT u.tool_name ORDER BY u.tool_name) AS tools,
           array_agg(DISTINCT u.file_path ORDER BY u.file_path)
               FILTER (WHERE u.file_path IS NOT NULL) AS files,
           array_agg(DISTINCT (u.input ->> 'skill') ORDER BY (u.input ->> 'skill'))
               FILTER (WHERE u.tool_name = 'Skill' AND u.input ->> 'skill' IS NOT NULL) AS skills
      FROM members m
      JOIN tools.uses u ON u.request_id = m.id
), errors AS (
    SELECT count(DISTINCT u.id) AS errors
      FROM members m
      JOIN tools.uses u ON u.request_id = m.id
      JOIN tools.results res ON res.tool_use_id = u.id AND res.is_error
), dispatched AS (
    SELECT array_agg(DISTINCT ag.name ORDER BY ag.name) AS agents
      FROM members m
      JOIN tools.uses u ON u.request_id = m.id
      JOIN agents.dispatches ad ON ad.tool_use_id = u.id
      JOIN agents.agents ag ON ag.id = ad.agent_id
), findings AS (
    SELECT count(*) AS findings
      FROM members m
      JOIN requests.diagnostics d ON d.request_id = m.id AND d.analyzer = 'weasel'
), tokens AS (
    SELECT sum(resp.input_tokens) AS input_tokens, sum(resp.output_tokens) AS output_tokens
      FROM members m
      JOIN responses.responses resp ON resp.request_id = m.id
), texts AS (
    SELECT string_agg(b.content, '' ORDER BY b.request_id, b.seq_ord) AS content
      FROM members m
      JOIN responses.stream_blocks b ON b.request_id = m.id
      JOIN responses.stream_block_types bt ON bt.id = b.block_type_id AND bt.code = 'text'
     WHERE m.conversation
), fresh AS (
    SELECT t.id,
           tt.calls AS tool_call_count,
           e.errors AS tool_error_count,
           COALESCE(tt.tools, '{}') AS tools_used,
           COALESCE(tt.files, '{}') AS files_touched,
           COALESCE(tt.skills, '{}') AS skills_used,
           COALESCE(d.agents, '{}') AS agents_dispatched,
           f.findings AS weasel_findings_count,
           COALESCE(tok.input_tokens, 0) AS total_input_tokens,
           COALESCE(tok.output_tokens, 0) AS total_output_tokens,
           x.content AS final_assistant_text,
           CASE
               WHEN t.subject_agent = 'main' AND cardinality(d.agents) = 1 THEN d.agents[1]
               ELSE t.subject_agent
           END AS subject_agent
      FROM memory.operator_turns t, tool_totals tt, errors e, dispatched d, findings f, tokens tok, texts x
     WHERE t.id = $1
)
UPDATE memory.operator_turns t
   SET tool_call_count = n.tool_call_count,
       tool_error_count = n.tool_error_count,
       tools_used = n.tools_used,
       files_touched = n.files_touched,
       skills_used = n.skills_used,
       agents_dispatched = n.agents_dispatched,
       weasel_findings_count = n.weasel_findings_count,
       total_input_tokens = n.total_input_tokens,
       total_output_tokens = n.total_output_tokens,
       final_assistant_text = n.final_assistant_text,
       subject_agent = n.subject_agent
  FROM fresh n
 WHERE t.id = n.id
   AND t.closed_at IS NOT NULL
   AND (t.tool_call_count, t.tool_error_count, t.tools_used, t.files_touched, t.skills_used,
        t.agents_dispatched, t.weasel_findings_count, t.total_input_tokens, t.total_output_tokens,
        t.final_assistant_text, t.subject_agent)
       IS DISTINCT FROM
       (n.tool_call_count, n.tool_error_count, n.tools_used, n.files_touched, n.skills_used,
        n.agents_dispatched, n.weasel_findings_count, n.total_input_tokens, n.total_output_tokens,
        n.final_assistant_text, n.subject_agent)
