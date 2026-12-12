SELECT ot.id
  FROM memory.supplied_items i
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
 WHERE i.id = $1
 FOR SHARE OF i, ot
