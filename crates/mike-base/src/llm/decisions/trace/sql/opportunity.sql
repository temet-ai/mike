INSERT INTO decisions.opportunities
       (id, point, variant, subject_key, group_key, trigger, mode, eligibility, reason, parent_id,
        session_id, operator_turn_id, request_id, evaluation_uuid, intervention_uuid, fleet_run_id,
        seat, message_uuid, check_receipt_id, commit_sha, project_id, client, role, first_asked_at,
        known_until, origin, machine_uuid)
SELECT DISTINCT ON (o.id)
       o.id, o.point, o.variant, o.subject_key, o.group_key, t.trigger, o.mode, o.eligibility, o.reason,
       t.parent, s.session_id, s.operator_turn_id, s.request_id, s.evaluation_uuid,
       s.intervention_uuid, s.fleet_run_id, s.seat, s.message_uuid, s.check_receipt_id, s.commit_sha,
       coalesce(s.project_id, x.project_id), coalesce(t.client, x.client), coalesce(t.role, x.kind),
       o.first_asked_at, o.known_until, o.captured, o.machine_uuid
  FROM jsonb_to_recordset($1) AS e(opportunity jsonb)
 CROSS JOIN LATERAL jsonb_to_record(e.opportunity) AS o(
       id uuid, point text, variant text, subject_key text, group_key text, mode text, eligibility text,
       reason text, first_asked_at timestamptz, known_until timestamptz, captured text,
       machine_uuid uuid, subject jsonb)
 CROSS JOIN LATERAL jsonb_to_record(o.subject) AS s(
       session_id bigint, operator_turn_id bigint, request_id bigint, evaluation_uuid uuid,
       intervention_uuid uuid, fleet_run_id bigint, seat text, message_uuid uuid,
       check_receipt_id bigint, commit_sha text, project_id bigint, trace jsonb)
 CROSS JOIN LATERAL jsonb_to_record(s.trace) AS t(trigger text, parent uuid, client text, role text)
  LEFT JOIN sessions.sessions x ON x.id = s.session_id
 ORDER BY o.id, o.eligibility = 'eligible' DESC, o.mode = 'on' DESC, o.first_asked_at
ON CONFLICT (id) DO UPDATE
   SET eligibility = CASE WHEN 'eligible' IN (opportunities.eligibility, excluded.eligibility)
                          THEN 'eligible' ELSE opportunities.eligibility END,
       reason = CASE WHEN 'eligible' IN (opportunities.eligibility, excluded.eligibility)
                     THEN NULL ELSE opportunities.reason END,
       mode = CASE WHEN 'on' IN (opportunities.mode, excluded.mode) THEN 'on' ELSE 'shadow' END
 WHERE opportunities.eligibility <> 'eligible' AND excluded.eligibility = 'eligible'
    OR opportunities.mode = 'shadow' AND excluded.mode = 'on'
