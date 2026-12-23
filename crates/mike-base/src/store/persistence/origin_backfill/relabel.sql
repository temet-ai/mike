-- Gives requests stored as a subagent's the origin and author today's classifier gives them. A
-- main-lane request belongs to no agent, so its persona and agent instance go. repair.rs then
-- removes an instance that stood only for such requests.
WITH wanted AS (
    SELECT x.request_id, o.id AS origin_id, a.id AS author_id,
           o.code IN ('primary', 'primary_first') AS main_lane
      FROM jsonb_to_recordset($1::jsonb) AS x(request_id bigint, new_origin text, new_author text)
      JOIN requests.turn_origins o ON o.code = x.new_origin
      JOIN requests.author_kinds a ON a.code = x.new_author
)
UPDATE requests.requests r
   SET turn_origin_id = w.origin_id,
       author_kind_id = w.author_id,
       subagent_persona = CASE WHEN w.main_lane THEN NULL ELSE r.subagent_persona END,
       agent_instance_id = CASE WHEN w.main_lane THEN NULL ELSE r.agent_instance_id END
  FROM wanted w, requests.turn_origins stored
 WHERE r.id = w.request_id
   AND stored.id = r.turn_origin_id
   AND stored.code = 'subagent'
   AND r.claude_code_agent_id IS NULL
RETURNING r.id AS "request_id!", r.session_id AS "session_id!", old.agent_instance_id AS "instance_id?"
