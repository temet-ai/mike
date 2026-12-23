WITH cards AS MATERIALIZED (
    SELECT i.id, i.session_id, i.request_id, i.supplied_at, t.slug,
           r.operator_turn_id, f.reply_window_segment_ids
      FROM memory.supplied_items i
      JOIN work.threads t ON t.id = i.thread_id
      JOIN requests.requests r ON r.id = i.request_id
      JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
     WHERE i.id = ANY($1::bigint[]) AND i.item_kind = 'card'
)
SELECT DISTINCT ON (c.id)
       c.id AS "item_id!", u.tool_name AS "tool_name!", c.slug AS "slug!"
  FROM cards c
  JOIN tools.uses u ON u.session_id = c.session_id
                   AND u.request_id >= c.request_id
                   AND u.tool_name ~ '(^|__)work_thread_(get|checkpoint|add_entry)$'
                   AND btrim(u.input->>'slug') = c.slug
  JOIN requests.requests called ON called.id = u.request_id
 WHERE called.operator_turn_id = c.operator_turn_id
    OR called.operator_turn_id = ANY(c.reply_window_segment_ids)
    OR u.created_at < c.supplied_at + interval '30 minutes'
 ORDER BY c.id, u.tool_name !~ 'work_thread_get$', u.created_at, u.id
