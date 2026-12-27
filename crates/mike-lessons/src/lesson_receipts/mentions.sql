-- Whether something was named while a span lasted. phrase: these words are in a prompt of its turns.
-- opening: they are in the prompt that began it. tool: a tool of this name was called in the session up
-- to the span's end. activity and repository: a prompt or any tool call of the span, by any agent,
-- matches the pattern; for a repository the project's folder counts too. names: the same, for anything that a
-- lesson names. A push or commit that the change record gives to this session counts as seen, proven or not, so
-- that one made by a script is never taken for none.
WITH spans AS MATERIALIZED (
    SELECT s.key, s.session_id, s.turns, r.operator_turn_id AS first_turn, p.project_path,
           ended.last_turn
      FROM jsonb_to_recordset($1::jsonb) AS s(
           key bigint, session_id bigint, request_id bigint, turns bigint[])
      JOIN requests.requests r ON r.id = s.request_id
      JOIN projects.projects p ON p.id = r.project_id
     CROSS JOIN LATERAL (SELECT max(t.id) AS last_turn FROM unnest(s.turns) t(id)) ended
),
asked AS (
    SELECT * FROM unnest($2::bigint[], $3::text[], $4::text[]) AS a(key, kind, wanted)
)
SELECT a.key, a.kind, a.wanted,
       CASE a.kind
       WHEN 'phrase' THEN EXISTS (
            SELECT 1 FROM memory.operator_turns ot
             WHERE ot.id = ANY (i.turns) AND strpos(ot.user_prompt, a.wanted) > 0)
       WHEN 'opening' THEN EXISTS (
            SELECT 1 FROM memory.operator_turns ot
             WHERE ot.id = i.first_turn AND strpos(ot.user_prompt, a.wanted) > 0)
       WHEN 'tool' THEN EXISTS (
            SELECT 1 FROM tools.uses u
              JOIN requests.requests q ON q.id = u.request_id
             WHERE u.session_id = i.session_id
               AND (q.operator_turn_id IS NULL OR q.operator_turn_id <= i.last_turn)
               AND u.tool_name ~ ('(^|__)(' || a.wanted || ')$'))
       ELSE (a.kind = 'repository' AND i.project_path ~* a.wanted)
            OR EXISTS (
            SELECT 1 FROM memory.operator_turns ot
             WHERE ot.id = ANY (i.turns) AND ot.user_prompt ~* a.wanted)
            OR EXISTS (
            SELECT 1 FROM requests.requests q
              JOIN tools.uses u ON u.request_id = q.id
             WHERE q.operator_turn_id = ANY (i.turns)
               AND (u.tool_name ~* a.wanted OR u.input::text ~* a.wanted))
            OR (a.kind = 'activity' AND EXISTS (
            SELECT 1 FROM workspace.change_events e
              JOIN memory.operator_turns ot ON ot.id = ANY (i.turns)
             WHERE e.session_id = i.session_id AND e.kind IN ('push', 'commit') AND a.wanted ~ e.kind
               AND e.at >= ot.created_at AND e.at <= coalesce(ot.closed_at, now())))
       END AS seen
  FROM asked a
  JOIN spans i ON i.key = a.key
