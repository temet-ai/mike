WITH reaped AS (
    UPDATE workspace.session_registrations r
       SET released_at = now(),
           reaped_at   = now()
     WHERE r.session_id = ANY($1)
       AND r.released_at IS NULL
 RETURNING r.session_id, r.project_id
),
ended AS (
    UPDATE sessions.sessions s
       SET ended_at = greatest(now(), l.last_active_at),
           ended_reason = e.reason
      FROM unnest($1::bigint[], $2::text[]) AS e(session_id, reason)
      JOIN reaped ON reaped.session_id = e.session_id
      JOIN sessions.session_lifecycle l ON l.session_id = e.session_id
     WHERE s.id = e.session_id
       AND l.ended_at IS NULL
 RETURNING s.id
),
ledger AS (
    INSERT INTO workspace.coordination_events
        (project_id, session_id, actor_label, kind_id, subject, detail)
    SELECT reaped.project_id, reaped.session_id, 'workspace-reaper',
           ek.id, s.session_uuid::text, '{}'::jsonb
      FROM reaped
      JOIN sessions.sessions s ON s.id = reaped.session_id
     CROSS JOIN workspace.event_kinds ek
     WHERE ek.code = 'reaped'
 RETURNING 1
)
SELECT (SELECT count(*) FROM reaped) AS "count!",
       (SELECT count(*) FROM ended) AS "ended!"
