WITH told AS (
    SELECT e.id, CASE WHEN k.is_open AND v.reaction <> 'no_response' THEN 'open_link' END AS held_by
      FROM decisions.effects e
      JOIN decisions.items i ON i.id = e.item_id
      JOIN memory.turn_verdicts v ON v.id = split_part(e.receipt, ':', 2)::bigint
      LEFT JOIN memory.reply_links_v k ON k.message_id = v.next_genuine_request_id
     WHERE e.consumer = 'turn_history'
       AND e.decided_at >= $1
       AND i.question_key IN ('reaction', 'finds_fault')
       AND e.receipt ~ '^turn_verdict:[0-9]+$'
       AND (e.overridden_by IS NULL OR e.overridden_by = 'open_link')
)
UPDATE decisions.effects e
   SET overridden_by = t.held_by
  FROM told t
 WHERE e.id = t.id
   AND e.overridden_by IS DISTINCT FROM t.held_by
