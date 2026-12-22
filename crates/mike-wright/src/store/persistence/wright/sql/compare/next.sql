SELECT f.id AS finding_id, p.id AS problem_id, p.cause_id, p.check_name, f.symptom, f.suspected_cause,
       f.confirmed_cause, f.cause_established, f.owning_part, f.kind, f.remedy, tried.failures,
       (f.cause_established AND EXISTS (
            SELECT 1
              FROM wright.cause_queue q
             WHERE q.cause_id IS DISTINCT FROM p.cause_id
               AND q.finding_id IS NULL AND q.followup_id IS NULL AND NOT q.remedied))
       OR EXISTS (
            SELECT 1
              FROM wright.followup_findings ff
              JOIN wright.followups mine ON mine.id = ff.followup_id
              JOIN wright.followups other ON other.check_name = mine.check_name AND other.id <> mine.id
             WHERE ff.finding_id = f.id
               AND mine.state = 'open' AND mine.issue_number IS NULL
               AND mine.created_at >= f.created_at
               AND other.state IN ('open', 'filed', 'handed_off', 'batched', 'stuck')
               AND NOT EXISTS (SELECT 1 FROM wright.followup_findings o
                                WHERE o.followup_id = other.id AND o.finding_id = f.id)) AS needed
  FROM wright.findings f
  LEFT JOIN wright.problems p ON p.id = f.problem_id
 CROSS JOIN LATERAL (
     SELECT count(*) AS failures
       FROM wright.investigations i
      WHERE i.compares = f.id AND i.state IN ('failed', 'killed', 'reconciled')
 ) tried
 WHERE f.compared_at IS NULL
 ORDER BY f.id DESC
 LIMIT 1
