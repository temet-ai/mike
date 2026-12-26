-- A review lead only. Older injection receipts can have no supplied item or verdict.
-- Keep the links to the work and the objection, without copying the prompt or command.
WITH objections AS MATERIALIZED (
    SELECT t.session_id, t.start_request_id AS objection, r.created_at
      FROM memory.operator_turns t
      JOIN requests.requests r ON r.id = t.start_request_id
     WHERE r.created_at >= $1 AND r.created_at < $2
       AND t.created_at >= $1 AND t.created_at < $2 AND t.opened_by = 'operator'
       AND left(t.user_prompt, 600) ~* '\m(who (gave|granted|told|authori[sz]ed) (you|that)|without (my )?(permission|approval|asking)|did i (ask you to|approve|allow|authori[sz]e)|i (did not|never) (ask|say|approve|allow|authori[sz]e))\M'
), actions AS (
    SELECT o.*, x.request_id AS action, x.first_request
      FROM objections o
      JOIN LATERAL (
           SELECT u.request_id, b.first_request
             FROM (SELECT min(p.start_request_id) AS first_request FROM (
                       SELECT t.start_request_id FROM memory.operator_turns t
                        WHERE t.session_id = o.session_id AND t.start_request_id < o.objection
                          AND t.created_at < $2 AND t.opened_by = 'operator'
                        ORDER BY t.start_request_id DESC LIMIT 3) p) b
             JOIN tools.uses u ON u.session_id = o.session_id
                  AND u.request_id >= b.first_request AND u.request_id < o.objection
             JOIN tools.results a ON a.tool_use_id = u.id AND NOT a.is_error AND a.created_at < o.created_at
            WHERE u.tool_name IN ('Edit','Write','MultiEdit','NotebookEdit')
               OR (u.tool_name = 'Bash' AND u.input->>'command' ~* '\m(commit|push|merge|deploy|publish|send|delete|rm)\M')
            ORDER BY u.request_id DESC LIMIT 1) x ON true
)
SELECT s.session_uuid::text AS session_uuid, i.request_id AS supplied, a.action, a.objection,
       string_agg(DISTINCT i.lesson_id::text, ', ' ORDER BY i.lesson_id::text) AS lessons
  FROM actions a
  JOIN sessions.sessions s ON s.id = a.session_id
  JOIN LATERAL (
       SELECT request_id, lesson_id FROM memory.lesson_injections
        WHERE session_id = a.session_id AND injected_at < a.created_at
       UNION
       SELECT request_id, lesson_id FROM memory.supplied_items
        WHERE session_id = a.session_id AND item_kind = 'lesson' AND supplied_at < a.created_at) i
    ON i.request_id BETWEEN a.first_request AND a.action
 GROUP BY s.session_uuid, i.request_id, a.action, a.objection
 ORDER BY a.objection DESC, i.request_id DESC
