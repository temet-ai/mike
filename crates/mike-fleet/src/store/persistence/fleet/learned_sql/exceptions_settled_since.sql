WITH excused AS MATERIALIZED (
    SELECT DISTINCT ON (f.checkout, f.path, f.rule_id, f.answered_at)
           f.id, f.checkout, f.path, f.rule_id, f.message, f.line, f.matched, f.fingerprint,
           f.answer, f.answer_reason, f.answer_ruling, f.answered_at, f.outcome_at, c.session_id, s.bytes
      FROM workspace.code_findings f
      JOIN workspace.change_events c ON c.id = f.change_event_id
      JOIN workspace.code_scans s    ON s.id = f.scan_id
     WHERE f.answered_at >= $1
       AND f.answer = 'kept'
       AND f.answer_reason IS NOT NULL
       AND f.answer_ruling <> 'Kept by the reason written beside the code.'
       AND c.session_id IS NOT NULL
     ORDER BY f.checkout, f.path, f.rule_id, f.answered_at, f.id
)
SELECT e.id,
       e.session_id,
       e.path,
       e.rule_id,
       e.message AS rule_says,
       e.line,
       e.matched,
       e.answer_reason AS reason,
       e.answered_at,
       e.answer_ruling = 'accepted by the operator' AS by_operator,
       e.outcome_at,
       later.id AS fixed_id,
       later.outcome_at AS fixed_at,
       r.id AS record_id,
       r.state,
       r.question_set AS variant,
       r.answers
  FROM excused e
  LEFT JOIN LATERAL (
        SELECT f.id, f.outcome_at
          FROM workspace.code_findings f
          JOIN workspace.code_scans s ON s.id = f.scan_id
         WHERE f.checkout = e.checkout
           AND f.path = e.path
           AND f.rule_id = e.rule_id
           AND f.fingerprint = e.fingerprint
           AND f.line = e.line
           AND f.matched = e.matched
           AND s.bytes = e.bytes
           AND f.found_at > e.answered_at
           AND f.outcome IN ('fixed', 'fixed_by_other')
         ORDER BY f.outcome_at, f.id
         LIMIT 1
       ) later ON true
  LEFT JOIN LATERAL (
        SELECT d.id, d.state, d.question_set, d.answers
          FROM decisions.records d
         WHERE d.point = 'code_finding_keep'
           AND d.mode = 'on'
           AND d.state <> '{}'::jsonb
           AND d.created_at BETWEEN e.answered_at - interval '2 minutes' AND e.answered_at + interval '5 seconds'
           AND d.state ->> 'file' = e.path
           AND d.state ->> 'rule' = e.rule_id
         ORDER BY d.id DESC
         LIMIT 1
       ) r ON true
 WHERE e.answer_ruling = 'accepted by the operator'
    OR later.id IS NOT NULL
 ORDER BY e.id
