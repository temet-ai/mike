SELECT t.finding_id, t.purpose, t.machine_uuid, t.session_uuid, t.program, t.model,
       t.context_tokens, t.total_usd, t.sha256, t.last_request_at, t.drop_reason,
       EXISTS (
           SELECT 1
             FROM wright.cause_merges m
            WHERE (m.root_cause_id IN (f.cause_id, p.cause_id)
                   OR m.absorbed_cause_id IN (f.cause_id, p.cause_id))
              AND GREATEST(m.created_at, m.separated_at) > f.created_at) AS cause_changed
  FROM wright.provider_threads t
  JOIN wright.findings f ON f.id = t.finding_id
  LEFT JOIN wright.problems p ON p.id = f.problem_id
 WHERE t.finding_id = $1
