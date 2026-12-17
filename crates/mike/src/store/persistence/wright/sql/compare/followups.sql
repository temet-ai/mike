SELECT fu.id, fu.title,
       fu.state = 'open' AND fu.issue_number IS NULL AND fu.created_at >= f.created_at
       AND ff.finding_id IS NOT NULL AS added
  FROM wright.findings f
  JOIN wright.problems p ON p.id = f.problem_id
  JOIN wright.followups fu ON fu.check_name = p.check_name
  LEFT JOIN wright.followup_findings ff ON ff.followup_id = fu.id AND ff.finding_id = f.id
 WHERE f.id = $1
   AND fu.state IN ('open', 'filed', 'handed_off', 'batched', 'stuck')
 ORDER BY fu.id DESC
 LIMIT 50
