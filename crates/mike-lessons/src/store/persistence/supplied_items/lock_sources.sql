SELECT f.operator_turn_id AS "turn_id!"
  FROM memory.supplied_items i
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
 WHERE i.id = $1
 FOR SHARE OF f
