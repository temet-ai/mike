SELECT r.id, r.created_at, r.point, r.mode, r.question_set, r.thresholds, r.model_requested, r.state,
       r.questions, r.outcome, r.error, r.answers, r.latency_ms, r.composed, r.applied, r.session_id,
       r.operator_turn_id,
       CASE WHEN r.point <> 'lesson_supply' THEN r.request_id END AS request_id, r.evaluation_uuid, r.intervention_uuid, r.fleet_run_id,
       r.seat, r.message_uuid, r.check_receipt_id, r.commit_sha, r.project_id, r.machine_uuid
  FROM decisions.records r
 WHERE r.id < coalesce((SELECT b.before_id FROM decisions.capture_backfills b WHERE b.job = $1),
                       9223372036854775807)
   AND r.created_at < now() - interval '10 minutes'
   AND r.mode IN ('on', 'shadow')
   AND NOT EXISTS (SELECT 1 FROM decisions.capture_backfills b WHERE b.job = $1 AND b.done)
   AND NOT EXISTS (SELECT 1 FROM decisions.attempts a WHERE a.record_id = r.id)
 ORDER BY r.id DESC
 LIMIT $2
