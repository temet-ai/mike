-- #737: a lesson or a thread card may go to a session again once more than ten prompts have passed
-- (mike-base lesson_cache/supply_hold.rs K_TURNS). Such a repeat is meant, so injection_repeats
-- leaves it out, whether mike or a client carried it. The prompts are counted from the newest
-- request before it that delivered the same block, not from the first one of the thread, so a
-- second copy that comes too soon after a meant one is still reported. A prompt that Claude Code
-- sends again keeps its prompt id and counts once.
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
       SELECT max(d.request_id) AS request_id
         FROM requests.injected_blocks d
        WHERE d.session_uuid = b.session_uuid
          AND d.source = b.source
          AND d.content_sha256 = b.content_sha256
          AND d.carrier IN ('proxy', 'client')
          AND d.request_id < b.request_id) delivered
    ON b.carrier IN ('proxy', 'client') AND b.source IN ('proxy-lessons', 'memory-keeper')
  LEFT JOIN LATERAL (
       SELECT count(*) AS prompts
         FROM (SELECT DISTINCT coalesce(r.claude_code_prompt_id, r.id::text)
                 FROM sessions.sessions s
                 JOIN requests.requests r ON r.session_id = s.id
                WHERE s.session_uuid = b.session_uuid
                  AND r.id > delivered.request_id
                  AND r.id <= b.request_id
                  AND r.turn_origin_id IN (1, 6)
                  AND NOT r.is_tool_loop
                  AND r.human_prompt <> ''
                LIMIT 11) prompt) since
    ON delivered.request_id IS NOT NULL
 WHERE b.repeat_of_request_id IS NOT NULL
   AND b.seen_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
   AND coalesce(since.prompts, 0) <= 10
 GROUP BY b.source, b.carrier
 ORDER BY count(*) DESC
 LIMIT 200$q$,
       expects = 'No session receives a block it already holds: each mike or tether block reaches a session once per thread root, and again only after a compaction cut it off, its content changed, or, for a lesson or a thread card, more than ten prompts passed since it last came. A re-create after a thread expired carries every block the session held, at the same place.',
       updated_at = now()
 WHERE name = 'injection_repeats';
