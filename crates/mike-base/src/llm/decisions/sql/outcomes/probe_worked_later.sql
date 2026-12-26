WITH answers AS (
    SELECT r.id AS record_id, r.created_at,
           (s ->> 'session_id')::bigint AS session_id,
           (s ->> 'is_probe')::boolean AS is_probe
      FROM decisions.records r
      CROSS JOIN LATERAL jsonb_array_elements(
               COALESCE(r.composed -> 'verdict' -> 'sessions', '[]'::jsonb)
           ) s
     WHERE r.point = 'probe_session'
       AND r.created_at >= now() - interval '30 days'
       AND r.applied = 'chosen'
),
committed AS (
    SELECT DISTINCT a.record_id, a.session_id
      FROM answers a
      JOIN workspace.change_events ce ON ce.session_id = a.session_id
     WHERE ce.kind = 'commit'
       AND ce.at > a.created_at
       AND ce.detail ->> 'author' IN ('shell', 'tool_call', 'fleet_seat_trailer')
       AND NOT ce.detail ? 'inferred'
),
typed AS (
    SELECT t.session_id, t.created_at,
           row_number() OVER (PARTITION BY t.session_id ORDER BY t.id) AS nth
      FROM memory.operator_turns t
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id
     WHERE t.session_id IN (SELECT session_id FROM answers)
       AND t.opened_by = 'operator'
       AND f.prompt_kind = 'genuine'
       AND NOT sessions.a_program_drives(t.session_id)
),
worked AS (
    SELECT record_id, session_id FROM committed
    UNION
    SELECT a.record_id, a.session_id
      FROM answers a
      JOIN typed t ON t.session_id = a.session_id AND t.nth = 3 AND t.created_at > a.created_at
),
per_record AS (
    SELECT a.record_id,
           CASE WHEN bool_or(a.is_probe) THEN 'wrong' ELSE 'right' END AS label,
           array_agg(a.session_id ORDER BY a.session_id) AS sessions
      FROM answers a
      JOIN worked w ON w.record_id = a.record_id AND w.session_id = a.session_id
     GROUP BY a.record_id
)
INSERT INTO decisions.outcomes (record_id, label, label_source, evidence)
SELECT p.record_id, p.label, 'session_worked_later',
       jsonb_build_object('worked_sessions', p.sessions)
  FROM per_record p
 WHERE NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                    WHERE o.record_id = p.record_id AND o.label_source = 'session_worked_later')
ON CONFLICT (record_id, label_source, label) DO NOTHING
