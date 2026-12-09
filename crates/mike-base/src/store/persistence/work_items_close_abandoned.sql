UPDATE agents.work_items w
   SET state = 'unknown',
       finished_at = GREATEST(COALESCE(lc.ended_at, lc.last_active_at), w.launched_at),
       summary = COALESCE(w.summary, 'its session went quiet and nothing reported how it ended')
  FROM sessions.session_lifecycle lc
 WHERE lc.session_id = w.session_id
   AND w.state = 'running'
   AND lc.last_active_at < now() - make_interval(hours => $1::int)
