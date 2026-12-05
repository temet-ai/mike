-- Every Wright SQL check is a bounded read: injection_repeats returns at most 200 rows, the
-- largest groups first, like the other checks.
SET LOCAL lock_timeout = '10s';

UPDATE wright.checks
   SET query = $q$SELECT 'injection'::text AS scope,
       (CASE b.carrier WHEN 'missed' THEN b.source || ' not replayed on a re-create'
                       ELSE b.source || ' repeated by ' || b.carrier END)::text AS resource,
       jsonb_build_object(
           'repeats', count(*),
           'sessions', count(DISTINCT b.session_uuid),
           'newest_request_id', max(b.request_id),
           'first_carried_by_request_id', (array_agg(b.repeat_of_request_id ORDER BY b.request_id DESC))[1],
           'example_session', (array_agg(b.session_uuid ORDER BY b.request_id DESC))[1],
           'window_hours', ($1->>'window_hours')::int) AS evidence
  FROM requests.injected_blocks b
 WHERE b.repeat_of_request_id IS NOT NULL
   AND b.seen_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
 GROUP BY b.source, b.carrier
 ORDER BY count(*) DESC
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'injection_repeats';
