WITH mine AS (
    SELECT c.*,
           row_number() OVER (PARTITION BY c.created_by_session, c.state = 'armed' ORDER BY c.id DESC) AS newest
      FROM launch.conditions c
     WHERE c.created_by_session = ANY ($1::uuid[])
       AND (c.state = 'armed' OR c.last_verdict IS NOT NULL)
)
SELECT m.created_by_session AS "session_uuid!",
       m.condition_uuid AS "condition_uuid!",
       m.state AS "state!",
       m.kind AS "kind!",
       m.spec AS "spec!",
       m.not_before AS "not_before!",
       m.deadline,
       m.last_verdict,
       m.last_verdict_reason,
       m.last_verdict_at
  FROM mine m
 WHERE m.state = 'armed' OR m.newest = 1
 ORDER BY m.id
