WITH due AS (
    SELECT id FROM steering.interventions
     WHERE wake_state = 'pending' AND deliver_after <= now()
     ORDER BY deliver_after
     LIMIT 50
     FOR UPDATE SKIP LOCKED
)
UPDATE steering.interventions i
   SET wake_state = 'delivering', wake_claimed_at = now(),
       wake_attempts = i.wake_attempts + 1
  FROM due
 WHERE i.id = due.id
RETURNING i.id AS "id!";
