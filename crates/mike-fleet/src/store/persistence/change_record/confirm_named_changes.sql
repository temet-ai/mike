UPDATE decisions.effects f
   SET status = 'delivered',
       receipt = 'change_event:' || e.id,
       delivered_at = q.settled_at,
       deliveries = f.deliveries + 1
  FROM workspace.change_author_questions q
  JOIN workspace.change_events e ON e.id = q.change_event_id
  LEFT JOIN sessions.sessions s ON s.id = e.session_id
 WHERE f.consumer = $1
   AND f.status = 'intended'
   AND f.destination = 'change:' || e.id
   AND q.settled_at IS NOT NULL
   AND f.effective #>> '{}' = coalesce('s' || s.id, $2)
