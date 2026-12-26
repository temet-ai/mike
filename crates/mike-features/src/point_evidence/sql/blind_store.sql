WITH ready AS (
        SELECT b.id, s.value, s.turn_id, s.said_at
          FROM decisions.blind_checks b
         CROSS JOIN LATERAL decisions.blind_state(b.id) s
         WHERE b.answered_at IS NULL
           AND b.opened_at IS NOT NULL
           AND ($1::uuid IS NULL OR b.key = $1)
           AND s.state = 'ready'
    )
UPDATE decisions.blind_checks b
   SET answered_at = now(), said_at = r.said_at, answer = r.value,
       proof = 'check:' || r.id || '/turn:' || r.turn_id
  FROM ready r
 WHERE b.id = r.id
   AND b.answered_at IS NULL
RETURNING b.id
