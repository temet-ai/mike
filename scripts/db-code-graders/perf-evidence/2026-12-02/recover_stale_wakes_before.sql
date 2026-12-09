UPDATE steering.interventions
   SET wake_state = 'abandoned', wake_resolved_at = now()
 WHERE wake_state = 'delivering'
   AND wake_claimed_at < now() - interval '120 seconds'
RETURNING id;
