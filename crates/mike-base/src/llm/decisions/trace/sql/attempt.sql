INSERT INTO decisions.attempts
       (id, opportunity_id, role, origin, outcome, error, answerer, answerer_revision, record_id,
        reused_record_id, thresholds, asked_at, took_ms, deadline_ms, timing, machine_uuid)
SELECT a.id, o.id, a.role, a.origin, a.outcome, a.error, a.answerer, a.answerer_revision,
       a.record_id, a.reused_record_id, a.thresholds, a.asked_at, a.took_ms, a.deadline_ms,
       nullif(a.timing, 'null'::jsonb),
       o.machine_uuid
  FROM jsonb_to_recordset($1) AS e(opportunity jsonb, attempt jsonb)
 CROSS JOIN LATERAL jsonb_to_record(e.opportunity) AS o(id uuid, machine_uuid uuid)
 CROSS JOIN LATERAL jsonb_to_record(e.attempt) AS a(
       id uuid, role text, origin text, outcome text, error text, answerer text,
       answerer_revision text, record_id bigint, reused_record_id bigint, thresholds jsonb,
       asked_at timestamptz, took_ms integer, deadline_ms integer, timing jsonb)
 WHERE jsonb_typeof(e.attempt) = 'object'
ON CONFLICT DO NOTHING
