-- A block a session already held (same source, same content, same thread root) that reached it
-- again is a repeat; a held block a re-create did not replay is a miss, and the API drops the
-- thinking after it. One problem per source and sender, so a new cause shows up in Wright's queue
-- without anyone looking. Reads requests.injected_blocks through its partial repeats index.
SET LOCAL lock_timeout = '10s';

INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, impact) VALUES
('injection_repeats', 'sessions', 'regular',
 'No session receives a block it already holds: each mike or tether block reaches a session once per thread root, and again only after a compaction cut it off or its content changed. A re-create after a thread expired carries every block the session held, at the same place.',
 'sql',
 $q$SELECT 'injection'::text AS scope,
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
 GROUP BY b.source, b.carrier$q$,
 '{"window_hours": 24}', 8)
ON CONFLICT (name) DO UPDATE
   SET cadence = EXCLUDED.cadence,
       query = EXCLUDED.query,
       expects = EXCLUDED.expects,
       params = EXCLUDED.params || wright.checks.params,
       updated_at = now();
