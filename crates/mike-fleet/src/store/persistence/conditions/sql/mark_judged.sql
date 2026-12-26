UPDATE launch.conditions
   SET judged_through = $2,
       last_verdict = $3,
       last_verdict_reason = $4,
       last_verdict_at = now()
 WHERE id = $1
   AND state = 'armed'
