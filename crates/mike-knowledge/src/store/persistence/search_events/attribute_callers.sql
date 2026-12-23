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
), resumed AS MATERIALIZED (
    SELECT c.caller, w.session_id
      FROM callers c
      CROSS JOIN LATERAL (
          SELECT w.session_id
            FROM agents.work_items w
           WHERE agents.process_startup_session(w.output_path) = c.caller
             AND w.session_id IS DISTINCT FROM c.session_id
           GROUP BY w.session_id
      ) w
), due AS MATERIALIZED (
    SELECT e.*, c.session_id AS started, COALESCE(c.unproxied, false) AS unproxied,
           m.caller IS NOT NULL AS resumes
      FROM open_events e
      LEFT JOIN callers c ON c.caller = e.caller
      LEFT JOIN (SELECT DISTINCT caller FROM resumed) m ON m.caller = e.caller
     WHERE e.session_id IS NULL OR m.caller IS NOT NULL
        OR e.created_at > now() - make_interval(secs => 2 * $4::float8)
), tasks AS MATERIALIZED (
    SELECT w.id, w.session_id, w.launched_at,
           agents.process_startup_session(w.output_path) AS process
      FROM (SELECT session_id FROM callers UNION SELECT session_id FROM resumed) s
      JOIN agents.work_items w ON w.session_id = s.session_id
), spans AS MATERIALIZED (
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
), started AS MATERIALIZED (
    SELECT e.id, e.started AS session_id, last_own.at AS last_own, next_own.at AS next_own
      FROM due e
      LEFT JOIN spans p ON p.session_id = e.started AND p.since <= e.created_at
                       AND COALESCE(p.until > e.created_at, true)
      LEFT JOIN LATERAL (
          SELECT r.created_at AS at
            FROM requests.requests r
            JOIN requests.turn_origins o ON o.id = r.turn_origin_id
           WHERE e.resumes AND r.session_id = e.started AND r.created_at <= e.created_at
             AND o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')
             AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
           ORDER BY r.created_at DESC
           LIMIT 1
      ) last_own ON true
      LEFT JOIN LATERAL (
          SELECT r.created_at AS at
            FROM requests.requests r
            JOIN requests.turn_origins o ON o.id = r.turn_origin_id
           WHERE e.resumes AND r.session_id = e.started AND r.created_at > e.created_at
             AND o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')
             AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
           ORDER BY r.created_at
           LIMIT 1
      ) next_own ON true
     WHERE e.started IS NOT NULL AND COALESCE(p.process_before, e.caller) = e.caller
), asking AS MATERIALIZED (
    SELECT id, session_id FROM started
    UNION ALL
    SELECT e.id, r.session_id
      FROM due e
      JOIN resumed r ON r.caller = e.caller
      JOIN spans p ON p.session_id = r.session_id AND p.since <= e.created_at
                  AND COALESCE(p.until > e.created_at, true)
      LEFT JOIN started s ON s.id = e.id
     WHERE (p.process_before = e.caller AND COALESCE(s.last_own <= p.since, true))
        OR (p.process_after = e.caller AND COALESCE(s.next_own > p.until, true))
), newest_requests AS (
    SELECT DISTINCT ON (e.id) e.id, a.session_id, r.id AS request_id, r.created_at
      FROM due e
      JOIN asking a ON a.id = e.id
      CROSS JOIN LATERAL (
          SELECT r.id, r.created_at
            FROM requests.requests r
            JOIN requests.turn_origins o ON o.id = r.turn_origin_id
           WHERE r.session_id = a.session_id
             AND r.created_at BETWEEN e.created_at - make_interval(secs => $6::float8) AND e.created_at
             AND GREATEST(r.created_at, r.completed_at) >= e.created_at - make_interval(secs => $4::float8)
             AND o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')
             AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
           ORDER BY r.created_at DESC, r.id DESC
           LIMIT 1
      ) r
     ORDER BY e.id, r.created_at DESC, r.id DESC
), own_calls AS (
    SELECT DISTINCT ON (e.id) e.id, u.session_id, u.request_id
      FROM due e
      JOIN asking a ON a.id = e.id
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id, u.created_at
            FROM tools.uses u
            JOIN requests.requests r ON r.id = u.request_id
           WHERE u.session_id = a.session_id
             AND u.created_at BETWEEN e.created_at - make_interval(secs => $6::float8) AND e.created_at
             AND GREATEST(r.created_at, r.completed_at) >= e.created_at - make_interval(secs => $4::float8)
             AND u.tool_name ~ ('(^|__)' || e.tool || '$')
             AND COALESCE(u.input ->> 'query', u.input ->> 'q', u.input ->> 'needle', '') = e.query
             AND NOT EXISTS (
                 SELECT 1 FROM memory.search_events earlier
                  WHERE earlier.caller_session_uuid = e.caller
                    AND earlier.created_at >= u.created_at
                    AND (earlier.created_at, earlier.id) < (e.created_at, e.id)
                    AND earlier.tool = e.tool AND earlier.query = e.query)
           ORDER BY u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     ORDER BY e.id, u.created_at DESC, u.request_id DESC
), calls_elsewhere AS (
    SELECT e.id, u.session_id, u.request_id
      FROM due e
      LEFT JOIN newest_requests n ON n.id = e.id
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id
            FROM tools.uses u
            JOIN sessions.sessions s ON s.id = u.session_id
           WHERE u.created_at BETWEEN e.created_at - make_interval(secs => $4::float8) AND e.created_at
             AND u.tool_name ~ ('(^|__)' || e.tool || '$')
             AND COALESCE(u.input ->> 'query', u.input ->> 'q', u.input ->> 'needle') = e.query
             AND s.launcher <> 'ask_kit'
             AND NOT EXISTS (
                 SELECT 1 FROM memory.search_events other
                  WHERE other.caller_session_uuid IN (
                            SELECT e.caller
                            UNION ALL
                            SELECT s.session_uuid
                            UNION ALL
                            SELECT agents.process_startup_session(w.output_path)
                              FROM agents.work_items w
                             WHERE w.session_id = u.session_id)
                    AND other.tool = e.tool AND other.query = e.query
                    AND other.created_at BETWEEN u.created_at
                                             AND u.created_at + make_interval(secs => $4::float8)
                    AND (other.caller_session_uuid <> e.caller
                         OR (other.created_at, other.id) < (e.created_at, e.id)))
           ORDER BY u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     WHERE e.caller IS NOT NULL AND e.query <> '' AND ($5::bigint IS NULL OR n.id IS NULL)
), unnamed_calls AS (
    SELECT e.id, u.session_id, u.request_id
      FROM due e
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id
            FROM tools.uses u
           WHERE u.created_at BETWEEN e.created_at - make_interval(secs => $3::float8) AND e.created_at
             AND u.tool_name LIKE '%' || e.tool
             AND u.input ->> 'query' = e.query
             AND u.session_id IS NOT NULL
           ORDER BY u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     WHERE e.caller IS NULL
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
   SET session_id = c.session_id, request_id = c.request_id
  FROM changed c
 WHERE e.id = c.id
RETURNING e.id
