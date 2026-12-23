-- #737: a lesson or a thread card may go to a session again once more than ten prompts have passed
-- (mike-base lesson_cache/supply_hold.rs K_TURNS). Such a repeat is meant, so injection_repeats
-- leaves it out. One that comes sooner is still reported.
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
  LEFT JOIN LATERAL (
       SELECT count(*) AS prompts
         FROM (SELECT 1
                 FROM sessions.sessions s
                 JOIN requests.requests r ON r.session_id = s.id
                WHERE s.session_uuid = b.session_uuid
                  AND r.id > b.repeat_of_request_id
                  AND r.id <= b.request_id
                  AND r.turn_origin_id IN (1, 6)
                  AND NOT r.is_tool_loop
                  AND r.human_prompt <> ''
                LIMIT 11) prompt) since
    ON b.carrier = 'proxy' AND b.source IN ('proxy-lessons', 'memory-keeper')
 WHERE b.repeat_of_request_id IS NOT NULL
   AND b.seen_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
   AND coalesce(since.prompts, 0) <= 10
 GROUP BY b.source, b.carrier
 ORDER BY count(*) DESC
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'injection_repeats';
