-- mike#1048: a session that starts as a copy of another one sends the copied history with its first
-- request, and mike stored the lesson and topic lines in it as supplies to the new session.
-- What mike sends with a request stands after the last answer in it; what stands before that answer was
-- there already. A row goes when its request has the line only before the last answer, and
--   * the request is the first of its session's own conversation, so the history is a copy, or
--   * the session has an earlier row of the same item from the same turn.
-- In a fleet seat's first turn the copied line was stored with the first request and the line mike sent
-- with the second one. The second row stays: it is the supply.
-- Rows from before the first recorded supply call (memory.lesson_supply_calls) are left alone.
-- Verdicts on the rows go with them (ON DELETE CASCADE), which locks each row before its verdict, as the
-- supply-verdict pass does. An older build that still runs can write such rows until it is replaced.
SET LOCAL lock_timeout = '5s';

WITH item AS MATERIALIZED (
    SELECT i.id, i.session_id, i.request_id, i.item_kind, i.lesson_id, i.topic, i.route, i.item_text,
           q.operator_turn_id
      FROM memory.supplied_items i
      JOIN requests.requests q ON q.id = i.request_id
     WHERE i.item_kind IN ('lesson', 'topic')
       AND i.route IN ('tether', 'mod')
       AND i.supplied_at >= timestamptz '2026-12-10 19:10:18+00'
),
suspect AS MATERIALIZED (
    SELECT i.*
      FROM item i
     WHERE NOT EXISTS (
               SELECT 1
                 FROM requests.requests before
                 JOIN requests.turn_origins o ON o.id = before.turn_origin_id
                WHERE before.session_id = i.session_id
                  AND before.id < i.request_id
                  AND o.code IN ('primary', 'primary_first'))
        OR EXISTS (
               SELECT 1
                 FROM item earlier
                WHERE earlier.session_id = i.session_id
                  AND earlier.id < i.id
                  AND earlier.route = i.route
                  AND earlier.operator_turn_id = i.operator_turn_id
                  AND (earlier.lesson_id = i.lesson_id OR earlier.topic = i.topic))
),
message AS MATERIALIZED (
    SELECT m.request_id, m.ord, m.message_id, r.code AS role,
           max(m.ord) FILTER (WHERE r.code = 'assistant') OVER (PARTITION BY m.request_id) AS answered
      FROM (SELECT DISTINCT request_id FROM suspect) s
      JOIN requests.messages m ON m.request_id = s.request_id
      JOIN messages.messages b ON b.id = m.message_id
      JOIN messages.roles r ON r.id = b.role_id
),
said AS MATERIALIZED (
    SELECT m.request_id, m.ord > m.answered AS is_new, part.text
      FROM message m
      JOIN messages.messages b ON b.id = m.message_id
      CROSS JOIN LATERAL (
           SELECT b.body ->> 'content' AS text
            WHERE jsonb_typeof(b.body -> 'content') = 'string'
           UNION ALL
           SELECT block ->> 'text'
             FROM jsonb_array_elements(CASE jsonb_typeof(b.body -> 'content')
                                            WHEN 'array' THEN b.body -> 'content' ELSE '[]' END) block
            WHERE block ->> 'type' = 'text') part
     WHERE m.answered IS NOT NULL
       AND m.role <> 'assistant'
),
copied AS (
    SELECT i.id
      FROM suspect i
      JOIN said ON said.request_id = i.request_id
       AND CASE i.item_kind
               WHEN 'lesson' THEN said.text ~ ('recorded from earlier sessions in this project.*\[lesson:'
                                               || i.lesson_id || '( rev:[0-9]+)?\]')
               ELSE strpos(said.text, i.item_text) > 0
           END
     GROUP BY i.id
    HAVING NOT bool_or(said.is_new)
)
DELETE FROM memory.supplied_items i USING copied WHERE i.id = copied.id;

-- Two requests the rule above cannot tell, named by row, request and lesson so that another
-- installation's rows with these ids stay. Request 1245089 is the first of a copy whose parent was
-- stopped before it answered, so the copied lines follow the last answer; mike's supply call for it gave
-- no lesson. Requests 1320333 and 1320446 only quote the lines in a tool result (#1024).
DELETE FROM memory.supplied_items i
 USING (VALUES (21671, 1245089, 2679),
               (21672, 1245089, 2969),
               (21673, 1245089, 3154),
               (21674, 1245089, 3289),
               (22537, 1320333, 2246),
               (22538, 1320333, 1),
               (22539, 1320446, 4101),
               (22540, 1320446, 3346)) AS wrong (id, request_id, lesson_id)
 WHERE i.id = wrong.id
   AND i.request_id = wrong.request_id
   AND i.lesson_id = wrong.lesson_id;
