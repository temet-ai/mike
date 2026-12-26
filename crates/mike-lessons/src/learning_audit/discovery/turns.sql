SELECT t.id, t.session_id, t.start_request_id, t.end_request_id, t.closed_at,
       v.reaction, v.delivery, v.evidence_quality, v.created_at AS judged_at,
       changed.request_id AS change_request_id, changed.agent_instance_id AS changer,
       seen.request_id AS observation_request_id,
       seen.id AS observation_use_id, seen.agent_instance_id AS observer, seen.answered_at AS observation_at,
       s.session_uuid::text AS session_uuid, p.id AS project_id, p.project_path
  FROM unnest($1::bigint[], $2::timestamptz[]) AS span(session_id, until)
  JOIN memory.operator_turns t ON t.session_id = span.session_id AND t.created_at < span.until
  JOIN sessions.sessions s ON s.id = t.session_id
  JOIN projects.projects p ON p.id = t.project_id
  -- Facts and verdicts are rewritten in place, so each is read only when what it says was known before `until`.
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  LEFT JOIN memory.turn_verdicts v ON v.id = t.live_verdict_id AND v.projected AND v.created_at < span.until
        AND v.next_genuine_request_id IS NOT DISTINCT FROM f.next_genuine_request_id
  LEFT JOIN LATERAL (
       SELECT u.request_id, r.agent_instance_id
         FROM tools.uses u JOIN requests.requests r ON r.id = u.request_id
        WHERE u.id = f.last_change_use_id AND u.created_at < span.until) changed ON true
  LEFT JOIN LATERAL (
       SELECT u.id, u.request_id, r.agent_instance_id, a.created_at AS answered_at
         FROM tools.uses u
         JOIN requests.requests r ON r.id = u.request_id
         JOIN tools.results a ON a.tool_use_id = u.id
        WHERE u.id = f.last_observation_use_id AND a.created_at < span.until) seen ON true
 ORDER BY t.session_id, t.start_request_id
