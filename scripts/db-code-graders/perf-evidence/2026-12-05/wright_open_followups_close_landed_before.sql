WITH rows AS (
SELECT f.id, f.kind, f.check_name, f.owning_part, f.title, f.body, f.state, f.issue_number, f.issue_url,
       f.attempts, f.fixer_session, f.fixer_machine, f.filed_at, f.handed_off_at, f.closed_at,
       f.closed_reason, f.created_at, f.updated_at
  FROM wright.followups f
 WHERE f.state = 'open'
   AND f.id IN (SELECT followup_id FROM wright.followup_findings)
 ORDER BY f.id
 LIMIT 500::bigint
), links AS (
SELECT ff.followup_id,
       array_agg(ff.finding_id ORDER BY ff.finding_id) AS findings,
       COALESCE(array_agg(DISTINCT fi.problem_id ORDER BY fi.problem_id)
                    FILTER (WHERE fi.problem_id IS NOT NULL), '{}') AS problems
  FROM wright.followup_findings ff
  JOIN wright.findings fi ON fi.id = ff.finding_id
 WHERE ff.followup_id = ANY(ARRAY(SELECT id FROM rows)::bigint[])
 GROUP BY ff.followup_id
)
SELECT r.*, l.findings, l.problems
  FROM rows r
  LEFT JOIN links l ON l.followup_id = r.id
 ORDER BY r.id
