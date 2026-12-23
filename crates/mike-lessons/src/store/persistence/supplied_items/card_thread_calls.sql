SELECT DISTINCT ON (i.id)
       i.id AS "item_id!", u.tool_name AS "tool_name!", t.slug AS "slug!"
  FROM memory.supplied_items i
  JOIN work.threads t ON t.id = i.thread_id
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
  JOIN tools.uses u ON u.session_id = i.session_id
                   AND u.request_id >= i.request_id
                   AND u.tool_name ~ '(^|__)work_thread_(get|checkpoint|add_entry)$'
                   AND u.input->>'slug' = t.slug
  JOIN requests.requests called ON called.id = u.request_id
 WHERE i.id = ANY($1::bigint[]) AND i.item_kind = 'card'
   AND (called.operator_turn_id = r.operator_turn_id
        OR called.operator_turn_id = ANY(f.reply_window_segment_ids)
        OR u.created_at < i.supplied_at + interval '30 minutes')
 ORDER BY i.id, u.tool_name !~ 'work_thread_get$', u.created_at, u.id
