-- #626 change A: the stale_launches check reads a session's last activity from
-- sessions.session_lifecycle instead of runtime.session_activity(), which change C drops. The
-- rewrite replaces only the lateral join and its column, so any other edit made to the stored
-- query through the API is kept. last_active_at is the latest request, heartbeat or lease renewal.
SET LOCAL lock_timeout = '2s';

UPDATE wright.checks
   SET query = replace(
                   replace(query,
                           'LEFT JOIN LATERAL runtime.session_activity(s.id) act ON TRUE',
                           'LEFT JOIN sessions.session_lifecycle act ON act.session_id = s.id'),
                   'act.observed_at', 'act.last_active_at'),
       updated_at = now()
 WHERE name = 'stale_launches'
   AND query LIKE '%LEFT JOIN LATERAL runtime.session_activity(s.id) act ON TRUE%';
