SELECT j.completed_at                                           AS "completed_at!",
       least(coalesce(first.id, j.id), j.id)                    AS "first_request!",
       least(coalesce(first.created_at, j.created_at), j.created_at) AS "first_at!"
  FROM requests.requests j
  LEFT JOIN memory.operator_turns t ON t.id = $3 AND t.session_id = $2
  LEFT JOIN requests.requests first ON first.id = t.start_request_id
 WHERE j.id = $1 AND j.session_id = $2 AND j.completed_at IS NOT NULL
