-- #737: a lesson or a thread card may go to a session again once more than ten prompts have passed
-- (mike-base lesson_cache/supply_hold.rs K_TURNS). Such a repeat is meant, so injection_repeats
-- leaves it out, whether mike or a client carried it. The prompts are counted from the newest
-- delivery of the same block before it, not from the first one of the thread, so a second copy
-- that comes too soon after a meant one is still reported. A prompt that Claude Code sends again
-- keeps its prompt id: it counts once, and the block it carries again is no repeat. A second copy
-- in one request, or later in the same turn, is. A request whose row is not written yet waits for
-- the next pass.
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
  LEFT JOIN requests.requests own ON own.id = b.request_id
  LEFT JOIN LATERAL (
       SELECT d.request_id, r.claude_code_prompt_id AS prompt_id
         FROM requests.injected_blocks d
         LEFT JOIN requests.requests r ON r.id = d.request_id
        WHERE d.session_uuid = b.session_uuid
          AND d.source = b.source
          AND d.content_sha256 = b.content_sha256
          AND d.carrier IN ('proxy', 'client')
          AND (d.request_id, d.id) < (b.request_id, b.id)
        ORDER BY d.request_id DESC, d.id DESC
        LIMIT 1) delivered
    ON b.carrier IN ('proxy', 'client') AND b.source IN ('proxy-lessons', 'memory-keeper')
  LEFT JOIN LATERAL (
       SELECT count(*) AS prompts
         FROM (SELECT DISTINCT coalesce(r.claude_code_prompt_id, r.id::text)
                 FROM requests.requests r
                WHERE r.session_id = own.session_id
                  AND r.id > delivered.request_id
                  AND r.id <= b.request_id
                  AND r.turn_origin_id IN (1, 6)
                  AND (r.claude_code_prompt_id = delivered.prompt_id) IS NOT TRUE
                  AND (r.claude_code_prompt_id IS NOT NULL
                       OR (NOT r.is_tool_loop AND r.human_prompt <> ''))
                LIMIT 11) prompt) since
    ON delivered.request_id IS NOT NULL
 WHERE b.repeat_of_request_id IS NOT NULL
   AND b.seen_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
   AND (delivered.request_id IS NULL
        OR delivered.request_id = b.request_id
        OR since.prompts BETWEEN 1 AND 10
        OR (since.prompts = 0 AND own.is_tool_loop AND own.human_prompt = ''))
   AND (delivered.request_id IS NULL OR own.id IS NOT NULL)
 GROUP BY b.source, b.carrier
 ORDER BY count(*) DESC
 LIMIT 200$q$,
       expects = 'No session receives a block it already holds: each mike or tether block reaches a session once per thread root, and again only after a compaction cut it off, its content changed, or, for a lesson or a thread card, more than ten prompts passed since it last came. A re-create after a thread expired carries every block the session held, at the same place.',
       updated_at = now()
 WHERE name = 'injection_repeats';
