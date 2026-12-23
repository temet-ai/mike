WITH open_events AS MATERIALIZED (
    SELECT e.id, e.tool, e.query, e.created_at, e.caller_session_uuid AS caller,
           e.session_id, e.request_id
      FROM memory.search_events e
     WHERE e.used_final_at IS NULL
       AND e.created_at > now() - make_interval(secs => $2::float8)
       AND (e.session_id IS NULL OR e.caller_session_uuid IS NOT NULL)
       AND ($5::bigint IS NULL OR e.id = $5::bigint)
), callers AS (
    SELECT DISTINCT caller FROM open_events WHERE caller IS NOT NULL
), process_sessions AS (
    SELECT c.caller, s.id AS session_id, false AS resumed
      FROM callers c
      JOIN sessions.sessions s ON s.session_uuid = c.caller
    UNION
    SELECT c.caller, s.id, true
      FROM callers c
      JOIN agents.work_items w ON agents.process_startup_session(w.output_path) = c.caller
      JOIN sessions.sessions s ON s.id = w.session_id AND s.session_uuid <> c.caller
), moved AS (
    SELECT DISTINCT caller FROM process_sessions WHERE resumed
), due AS MATERIALIZED (
    SELECT e.*, m.caller IS NOT NULL AS moved
      FROM open_events e
      LEFT JOIN moved m ON m.caller = e.caller
     WHERE e.session_id IS NULL OR m.caller IS NOT NULL
        OR e.created_at > now() - make_interval(secs => $4::float8)
), newest_requests AS (
    SELECT DISTINCT ON (e.id) e.id, p.session_id, r.id AS request_id, r.created_at
      FROM due e
      JOIN process_sessions p ON p.caller = e.caller
      CROSS JOIN LATERAL (
          SELECT r.id, r.created_at
            FROM requests.requests r
            JOIN requests.turn_origins o ON o.id = r.turn_origin_id
           WHERE r.session_id = p.session_id
             AND r.created_at BETWEEN e.created_at - make_interval(secs => $4::float8) AND e.created_at
             AND o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')
             AND r.params ->> 'max_tokens' IS DISTINCT FROM '1'
           ORDER BY r.created_at DESC, r.id DESC
           LIMIT 1
      ) r
     ORDER BY e.id, r.created_at DESC, r.id DESC
), own_calls AS (
    SELECT e.id, u.session_id, u.request_id, u.created_at
      FROM due e
      JOIN process_sessions p ON p.caller = e.caller
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id, u.created_at
            FROM tools.uses u
           WHERE u.session_id = p.session_id
             AND u.created_at BETWEEN e.created_at - make_interval(secs => $4::float8) AND e.created_at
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
), calls_elsewhere AS (
    SELECT e.id, u.session_id, u.request_id, u.created_at
      FROM due e
      LEFT JOIN newest_requests n ON n.id = e.id
      LEFT JOIN own_calls own ON own.id = e.id
      CROSS JOIN LATERAL (
          SELECT u.session_id, u.request_id, u.created_at
            FROM tools.uses u
            JOIN sessions.sessions s ON s.id = u.session_id
           WHERE u.created_at BETWEEN e.created_at - make_interval(
                     secs => CASE WHEN e.caller IS NULL THEN $3::float8 ELSE $4::float8 END)
                 AND e.created_at
             AND u.tool_name ~ ('(^|__)' || e.tool || '$')
             AND COALESCE(u.input ->> 'query', u.input ->> 'q', u.input ->> 'needle') = e.query
             AND (e.caller IS NULL OR s.launcher IS DISTINCT FROM 'ask_kit')
             AND NOT EXISTS (
                 SELECT 1 FROM memory.search_events other
                  WHERE other.tool = e.tool AND other.query = e.query
                    AND other.created_at >= u.created_at
                    AND (other.caller_session_uuid = e.caller
                             AND (other.created_at, other.id) < (e.created_at, e.id)
                         OR other.caller_session_uuid = s.session_uuid
                             AND other.created_at <= u.created_at + make_interval(secs => $4::float8)))
           ORDER BY u.created_at DESC, u.id DESC
           LIMIT 1
      ) u
     WHERE e.query <> '' AND own.id IS NULL AND (e.moved OR n.id IS NULL)
), asked AS (
    SELECT DISTINCT ON (f.id) f.id, f.session_id, f.request_id
      FROM (
          SELECT id, session_id, request_id, created_at, 1 AS tier FROM own_calls
          UNION ALL
          SELECT id, session_id, request_id, created_at, 1 FROM calls_elsewhere
          UNION ALL
          SELECT id, session_id, request_id, created_at, 2 FROM newest_requests
      ) f
     ORDER BY f.id, f.tier, f.created_at DESC, f.request_id DESC
), changed AS (
    SELECT a.id, a.session_id, a.request_id
      FROM asked a
      JOIN due e ON e.id = a.id
     WHERE (e.session_id, e.request_id) IS DISTINCT FROM (a.session_id, a.request_id)
     ORDER BY a.id
     LIMIT $1::bigint
)
UPDATE memory.search_events e
   SET session_id = c.session_id, request_id = c.request_id
  FROM changed c
 WHERE e.id = c.id
RETURNING e.id
