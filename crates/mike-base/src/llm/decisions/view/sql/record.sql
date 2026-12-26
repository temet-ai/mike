SELECT r.id, r.point, r.created_at AS at, r.mode, r.question_set, r.model_requested, r.served_model,
       r.outcome, CASE WHEN held.why IS NULL THEN r.error END AS error, r.latency_ms, r.thresholds,
       CASE WHEN held.why IS NULL THEN r.state ELSE '{}' END AS state,
       CASE WHEN held.why IS NULL THEN r.questions ELSE types.questions END AS questions, r.answers,
       CASE WHEN held.why IS NULL OR r.composed IS NULL THEN r.composed
            ELSE jsonb_build_object('verdict', jsonb_build_object('score', r.composed -> 'verdict' -> 'score'))
            END AS composed,
       held.why AS text_held,
       r.applied, s.session_uuid, s.title AS session_title, r.operator_turn_id, r.request_id,
       r.message_uuid, r.commit_sha, r.fleet_run_id, r.seat, m.name AS machine,
       coalesce(l.labels, '[]'::jsonb) AS labels
  FROM decisions.records r
 CROSS JOIN LATERAL (SELECT decisions.why_text_is_held(r.id) AS why) held
 CROSS JOIN LATERAL (
       SELECT coalesce(jsonb_object_agg(q.key, jsonb_build_object('type', q.value -> 'type')), '{}') AS questions
         FROM jsonb_each(CASE jsonb_typeof(r.questions) WHEN 'object' THEN r.questions END) q) types
  LEFT JOIN sessions.sessions s ON s.id = r.session_id
  LEFT JOIN projects.machines m ON m.machine_uuid = r.machine_uuid
  LEFT JOIN LATERAL (
       SELECT jsonb_agg(jsonb_build_object(
                  'writer', o.writer, 'source', o.label_source, 'right', o.label = 'right',
                  'detail', CASE WHEN held.why IS NULL THEN o.evidence ELSE '{}' END, 'at', o.labelled_at) ORDER BY o.labelled_at, o.id) AS labels
         FROM decisions.outcomes o WHERE o.record_id = r.id) l ON true
 WHERE r.id = $1
