SELECT w.id
  FROM state.session_work w
 WHERE w.id IN (
       SELECT i.work_id
         FROM state.session_inputs i
         JOIN requests.requests r ON r.id=i.request_id
        WHERE i.turn_id IS NULL AND i.completed_at IS NULL AND i.event<>'quiescence'
          AND r.operator_turn_id IS NULL
          AND r.completed_at<=now()-make_interval(secs=>$1::int))
   AND w.actor_kind='fleet_steerer' AND w.status<>'waiting'
 ORDER BY w.id
   FOR UPDATE OF w SKIP LOCKED
