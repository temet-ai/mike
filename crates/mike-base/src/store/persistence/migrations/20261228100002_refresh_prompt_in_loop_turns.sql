-- Counts the turns 20261228100000 opened and 20261228100001 filled (temet-ai/mike#574): tool
-- calls, errors, tools, files, skills, agents, tokens and text, the figures the live path
-- writes when it closes a turn. A closed turn that starts at a tool-loop request and was created
-- in the last 15 days with no tool call count yet is counted.
SET LOCAL lock_timeout = '5s';
SET LOCAL jit = off;

SELECT memory.refresh_inherited_turns(array_agg(t.id))
  FROM memory.operator_turns t
  JOIN requests.requests s ON s.id = t.start_request_id
  JOIN requests.turn_types tt ON tt.id = s.turn_type_id AND tt.code = 'tool_loop'
 WHERE t.created_at > now() - interval '15 days'
   AND t.closed_at IS NOT NULL
   AND t.tool_call_count IS NULL
HAVING count(*) > 0;
