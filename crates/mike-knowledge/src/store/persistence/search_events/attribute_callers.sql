WITH open_events AS MATERIALIZED (
    SELECT e.id, e.tool, e.query, e.created_at, e.caller_session_uuid AS caller,
           e.session_id, e.request_id
      FROM memory.search_events e
     WHERE e.used_final_at IS NULL
       AND e.created_at > now() - make_interval(secs => $2::float8)
       AND (e.session_id IS NULL OR e.caller_session_uuid IS NOT NULL)
       AND ($5::bigint IS NULL OR e.id = $5::bigint)
), callers AS MATERIALIZED (
    SELECT c.caller, s.id AS session_id, COALESCE(s.kind IN ('codex', 'agy'), false) AS unproxied
      FROM (SELECT DISTINCT caller FROM open_events WHERE caller IS NOT NULL) c
      LEFT JOIN sessions.sessions s ON s.session_uuid = c.caller
), process_tasks AS MATERIALIZED (
    SELECT c.caller, w.id, w.session_id, w.launched_at
      FROM callers c
      CROSS JOIN LATERAL (
          SELECT w.id, w.session_id, w.launched_at
            FROM agents.work_items w
           WHERE agents.process_startup_session(w.output_path) = c.caller
          OFFSET 0
      ) w
), resumed AS MATERIALIZED (
    SELECT DISTINCT t.caller, t.session_id
      FROM process_tasks t
      JOIN callers c ON c.caller = t.caller
     WHERE t.session_id IS DISTINCT FROM c.session_id
), due AS MATERIALIZED (
    SELECT e.*, c.session_id AS started, COALESCE(c.unproxied, false) AS unproxied,
           m.caller IS NOT NULL AS resumes
      FROM open_events e
      LEFT JOIN callers c ON c.caller = e.caller
      LEFT JOIN (SELECT DISTINCT caller FROM resumed) m ON m.caller = e.caller
     WHERE e.session_id IS NULL OR m.caller IS NOT NULL
        OR e.created_at > now() - make_interval(secs => 2 * $4::float8)
), process_spans AS MATERIALIZED (
    SELECT t.caller, t.launched_at AS since, t.session_id AS session_before,
           lead(t.launched_at) OVER by_process AS until,
           lead(t.session_id) OVER by_process AS session_after
      FROM process_tasks t
    WINDOW by_process AS (PARTITION BY t.caller ORDER BY t.launched_at, t.id)
    UNION ALL
    (SELECT DISTINCT ON (t.caller)
            t.caller, '-infinity'::timestamptz, NULL::bigint, t.launched_at, t.session_id
       FROM process_tasks t
      ORDER BY t.caller, t.launched_at, t.id)
), tasks AS MATERIALIZED (
    SELECT w.id, w.session_id, w.launched_at,
           agents.process_startup_session(w.output_path) AS process
      FROM (SELECT session_id FROM resumed
            UNION
            SELECT started FROM due WHERE resumes) s
      JOIN agents.work_items w ON w.session_id = s.session_id
), session_spans AS MATERIALIZED (
    SELECT t.session_id, t.launched_at AS since, t.process AS process_before,
           lead(t.launched_at) OVER by_session AS until,
           lead(t.process) OVER by_session AS process_after
      FROM tasks t
     WHERE t.process IS NOT NULL
    WINDOW by_session AS (PARTITION BY t.session_id ORDER BY t.launched_at, t.id)
    UNION ALL
    (SELECT DISTINCT ON (t.session_id)
            t.session_id, '-infinity'::timestamptz, NULL::uuid, t.launched_at, t.process
       FROM tasks t
      WHERE t.process IS NOT NULL
      ORDER BY t.session_id, t.launched_at, t.id)
), moments AS MATERIALIZED (
    SELECT e.id, e.caller, e.created_at, p.session_before, p.session_after,
           COALESCE(o.process_before, e.caller) = e.caller AS at_home,
           last_own.at AS last_own, next_sent.at AS next_sent
      FROM due e
      JOIN process_spans p ON p.caller = e.caller AND p.since <= e.created_at
                          AND COALESCE(p.until > e.created_at, true)
      LEFT JOIN session_spans o ON o.session_id = e.started AND o.since <= e.created_at
                               AND COALESCE(o.until > e.created_at, true)
      LEFT JOIN LATERAL (
          SELECT r.created_at AS at
            FROM requests.requests r
           WHERE r.session_id = e.started AND r.created_at <= e.created_at
             AND r.turn_origin_id = ANY (ARRAY(
                     SELECT o.id FROM requests.turn_origins o
                      WHERE o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')))
             AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
           ORDER BY r.created_at DESC
           LIMIT 1
      ) last_own ON true
      LEFT JOIN LATERAL (
          SELECT min(r.at) AS at
            FROM (VALUES (e.started), (NULLIF(p.session_before, p.session_after))) v (session_id)
            CROSS JOIN LATERAL (
                SELECT r.created_at AS at
                  FROM requests.requests r
                 WHERE r.session_id = v.session_id AND r.created_at > e.created_at
                   AND r.turn_origin_id = ANY (ARRAY(
                     SELECT o.id FROM requests.turn_origins o
                      WHERE o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')))
                   AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
                 ORDER BY r.created_at
                 LIMIT 1
            ) r
      ) next_sent ON true
     WHERE e.resumes
), asking AS MATERIALIZED (
    SELECT m.id, r.session_id, false AS away,
           t.process_before = m.caller
           AND (r.session_id = m.session_before
                OR t.since >= m.created_at - make_interval(secs => $6::float8))
           AND NOT COALESCE(m.at_home AND m.last_own > t.since, false) AS ran_before,
           t.process_after = m.caller
           AND r.session_id = m.session_after
           AND COALESCE(m.next_sent > t.until, true) AS ran_after
      FROM moments m
      JOIN resumed r ON r.caller = m.caller
      JOIN session_spans t ON t.session_id = r.session_id AND t.since <= m.created_at
                          AND COALESCE(t.until > m.created_at, true)
    UNION ALL
    SELECT e.id, e.started, NOT COALESCE(m.at_home, true), true, false
      FROM due e
      LEFT JOIN moments m ON m.id = e.id
     WHERE e.started IS NOT NULL
), recent_requests AS MATERIALIZED (
    SELECT e.id, a.session_id, a.away, a.ran_before, r.id AS request_id, r.created_at, r.late
      FROM due e
      JOIN asking a ON a.id = e.id AND (a.ran_before OR a.ran_after)
      CROSS JOIN LATERAL (
          SELECT r.id, r.created_at,
                 GREATEST(r.created_at - e.created_at, interval '0') AS late
            FROM requests.requests r
           WHERE r.session_id = a.session_id
             AND r.created_at BETWEEN e.created_at - make_interval(secs => $6::float8)
                                  AND e.created_at + make_interval(secs => $7::float8)
             AND GREATEST(r.created_at, r.completed_at) >= e.created_at - make_interval(secs => $4::float8)
             AND r.turn_origin_id = ANY (ARRAY(
                     SELECT o.id FROM requests.turn_origins o
                      WHERE o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')))
             AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
           ORDER BY late, r.created_at DESC, r.id DESC
           LIMIT 1
      ) r
), newest_requests AS (
    SELECT DISTINCT ON (r.id) r.id, r.session_id, r.request_id
      FROM recent_requests r
     ORDER BY r.id, r.away, r.late, r.created_at DESC, r.request_id DESC
), own_calls AS (
    SELECT DISTINCT ON (e.id) e.id, u.session_id, u.request_id
      FROM due e
      JOIN asking a ON a.id = e.id AND (a.ran_before OR a.ran_after)
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id, u.created_at,
                 GREATEST(u.created_at - e.created_at, interval '0') AS late
            FROM tools.uses u
            JOIN requests.requests r ON r.id = u.request_id
           WHERE u.session_id = a.session_id
             AND u.created_at BETWEEN e.created_at - make_interval(secs => $6::float8)
                                  AND e.created_at + make_interval(secs => $7::float8)
             AND GREATEST(r.created_at, r.completed_at) >= e.created_at - make_interval(secs => $4::float8)
             AND u.tool_name ~ ('(^|__)' || e.tool || '$')
             AND COALESCE(u.input ->> 'query', u.input ->> 'q', u.input ->> 'needle', '') = e.query
             AND NOT EXISTS (
                 SELECT 1 FROM memory.search_events earlier
                  WHERE earlier.caller_session_uuid = e.caller
                    AND earlier.created_at >= u.created_at
                    AND (earlier.created_at, earlier.id) < (e.created_at, e.id)
                    AND earlier.tool = e.tool AND earlier.query = e.query)
             AND (u.created_at <= e.created_at
                  OR NOT EXISTS (
                      SELECT 1 FROM tools.uses before
                       WHERE before.session_id = u.session_id
                         AND before.created_at BETWEEN e.created_at - make_interval(secs => $4::float8)
                                                   AND e.created_at
                         AND before.tool_name = u.tool_name
                         AND COALESCE(before.input ->> 'query', before.input ->> 'q',
                                      before.input ->> 'needle', '') = e.query))
           ORDER BY late, u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     ORDER BY e.id, u.late, u.created_at DESC, u.request_id DESC
), calls_elsewhere AS (
    SELECT e.id, u.session_id, u.request_id
      FROM due e
      LEFT JOIN (
          SELECT r.id, max(r.created_at) FILTER (WHERE r.ran_before AND r.late = interval '0') AS created_at
            FROM recent_requests r
           GROUP BY r.id
      ) n ON n.id = e.id
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id
            FROM tools.uses u
            JOIN requests.requests r ON r.id = u.request_id
            JOIN sessions.sessions s ON s.id = u.session_id
           WHERE u.created_at BETWEEN GREATEST(n.created_at, e.created_at - make_interval(secs => $6::float8))
                                  AND e.created_at + CASE WHEN n.created_at IS NULL
                                                              THEN make_interval(secs => $7::float8)
                                                              ELSE interval '0' END
             AND GREATEST(r.created_at, r.completed_at) >= e.created_at - make_interval(secs => $4::float8)
             AND u.tool_name ~ ('(^|__)' || e.tool || '$')
             AND COALESCE(u.input ->> 'query', u.input ->> 'q', u.input ->> 'needle') = e.query
             AND s.launcher <> 'ask_kit'
             AND NOT EXISTS (
                 SELECT 1 FROM memory.search_events other
                  WHERE other.tool = e.tool AND other.query = e.query
                    AND other.created_at >= u.created_at
                    AND CASE WHEN other.caller_session_uuid = e.caller
                             THEN (other.created_at, other.id) < (e.created_at, e.id)
                             WHEN other.request_id = u.request_id
                             THEN other.caller_session_uuid = s.session_uuid
                                  OR other.caller_session_uuid IS NOT NULL
                                     AND (other.created_at, other.id) < (e.created_at, e.id)
                             END)
           ORDER BY GREATEST(u.created_at - e.created_at, interval '0'), u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     WHERE e.caller IS NOT NULL AND e.query <> '' AND ($5::bigint IS NULL OR n.id IS NULL)
), unnamed_calls AS (
    SELECT e.id, u.session_id, u.request_id
      FROM due e
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id
            FROM tools.uses u
           WHERE u.created_at BETWEEN e.created_at - make_interval(secs => $3::float8)
                                  AND e.created_at + make_interval(secs => $7::float8)
             AND u.tool_name LIKE '%' || e.tool
             AND u.input ->> 'query' = e.query
             AND u.session_id IS NOT NULL
           ORDER BY GREATEST(u.created_at - e.created_at, interval '0'), u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     WHERE e.caller IS NULL AND $5::bigint IS NULL
), asked AS (
    SELECT DISTINCT ON (f.id) f.id, f.session_id, f.request_id
      FROM (
          SELECT id, session_id, request_id, 1 AS tier FROM own_calls
          UNION ALL
          SELECT id, session_id, request_id, 1 FROM unnamed_calls
          UNION ALL
          SELECT id, session_id, request_id, 2 FROM calls_elsewhere
          UNION ALL
          SELECT id, session_id, request_id, 3 FROM newest_requests
          UNION ALL
          SELECT id, started, NULL, 4 FROM due WHERE unproxied
      ) f
     ORDER BY f.id, f.tier
), changed AS (
    SELECT e.id, a.session_id, a.request_id
      FROM due e
      LEFT JOIN asked a ON a.id = e.id
     WHERE (e.session_id, e.request_id) IS DISTINCT FROM (a.session_id, a.request_id)
     ORDER BY e.id
     LIMIT $1::bigint
)
UPDATE memory.search_events e
   SET session_id = c.session_id, request_id = c.request_id,
       used_references = '{}', used_checked_at = NULL
  FROM changed c
 WHERE e.id = c.id
RETURNING e.id
