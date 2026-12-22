SELECT jsonb_build_object(
           'problem_id', p.id, 'check', p.check_name, 'scope', p.scope,
           'resource', left(p.resource, 200), 'opened_at', p.opened_at, 'last_seen_at', p.last_seen_at,
           'cause_id', p.cause_id,
           'followups', COALESCE(f.followups, '[]'::jsonb))
  FROM wright.problems p
  LEFT JOIN LATERAL (
      SELECT jsonb_agg(DISTINCT jsonb_build_object(
                 'followup_id', fu.id, 'state', fu.state, 'issue_number', fu.issue_number)) AS followups
        FROM wright.findings x
        JOIN wright.followup_findings ff ON ff.finding_id = x.id
        JOIN wright.followups fu ON fu.id = ff.followup_id
       WHERE x.problem_id = p.id
  ) f ON true
 WHERE p.state = 'open' AND NOT (p.id = ANY($1))
 ORDER BY p.last_seen_at DESC, p.id DESC
 LIMIT $2
