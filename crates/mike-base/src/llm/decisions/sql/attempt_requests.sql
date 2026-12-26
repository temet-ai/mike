-- The captured request that each of these decision attempts was made for. The first one found counts. A
-- prompt is recognised by its text, so a request that repeats an earlier one, with the same prompt id and
-- the same text, is a retry of that one and proves nothing about a later question.
-- A step is recognised by the result of the tool call it ended with ($4, the call's own id). Only the first
-- request with that result is the next one: a later one that sends the history again proves nothing.
INSERT INTO decisions.attempt_requests (attempt_id, request_id, how)
SELECT asked.attempt_id, r.id, $3
  FROM unnest($1::uuid[]) AS asked(attempt_id)
  JOIN requests.requests r ON r.id = $2
 WHERE CASE $3
       WHEN 'prompt' THEN NOT EXISTS (
            SELECT 1 FROM requests.requests before
             WHERE before.session_id = r.session_id AND before.id < r.id
               AND before.claude_code_prompt_id = r.claude_code_prompt_id
               AND before.human_prompt = r.human_prompt)
       WHEN 'tool_result' THEN $4::text IS NOT NULL AND NOT EXISTS (
            SELECT 1 FROM tools.uses done
             WHERE done.wire_tool_use_id = $4
               AND (done.session_id <> r.session_id
                    OR EXISTS (SELECT 1 FROM tools.results before
                                WHERE before.tool_use_id = done.id AND before.request_id < r.id)))
       ELSE true END
ON CONFLICT (attempt_id) DO NOTHING
