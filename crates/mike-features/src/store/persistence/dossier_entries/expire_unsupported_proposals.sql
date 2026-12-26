WITH support AS (
        SELECT p.id, p.status, p.decision_note, count(DISTINCT d.session_id) AS sessions
          FROM memory.directive_proposals p
          LEFT JOIN memory.directive_proposal_evidence e
            ON e.proposal_id = p.id AND e.kind = 'dossier_entry'
          LEFT JOIN memory.dossier_entries d
            ON d.id = e.ref_id AND d.status <> 'withdrawn'
         WHERE p.source = 'repeated_directive'
           AND p.status = 'open'
           AND NOT EXISTS (SELECT 1 FROM memory.directive_withdrawals w
                            WHERE w.proposal_id = p.id AND w.restored_because = 'by_hand')
         GROUP BY p.id
        HAVING count(DISTINCT d.session_id) < $1
    ), expired AS (
        UPDATE memory.directive_proposals p
           SET status = 'expired',
               decision_note = 'fewer sessions than needed still hold this directive in the operator''s own words'
          FROM support s
         WHERE p.id = s.id AND p.status = 'open'
        RETURNING p.id, p.status, p.decision_note
    )
INSERT INTO memory.directive_withdrawals (proposal_id, reason, facts, before, after)
SELECT s.id, 'too_few_sessions_left',
       jsonb_build_object('sessions_left', s.sessions, 'sessions_needed', $1),
       jsonb_build_object('status', s.status, 'decision_note', s.decision_note),
       jsonb_build_object('status', x.status, 'decision_note', x.decision_note)
  FROM support s
  JOIN expired x ON x.id = s.id
