WITH asked AS (
        SELECT r.session_id, max(r.created_at) AS last_at
          FROM decisions.records r
         WHERE r.point = $4
           AND r.created_at >= $1
         GROUP BY r.session_id
    )
SELECT s.id
  FROM sessions.sessions s
  LEFT JOIN asked a ON a.session_id = s.id
 WHERE s.last_seen >= $1
   AND COALESCE(s.kind, 'unknown') = ANY($2)
   AND EXISTS (SELECT 1
                 FROM memory.dossier_entries d
                 JOIN memory.operator_turns t ON t.id = d.operator_turn_id
                 JOIN memory.turn_facts f ON f.operator_turn_id = t.id
                WHERE d.session_id = s.id
                  AND d.kind = 'directive'
                  AND (d.status = 'open' OR d.data ->> 'withheld' = 'unanswered')
                  AND NOT d.data ? 'decided_by'
                  AND f.prompt_kind = 'genuine'
                  AND (t.opened_by IS NULL OR t.opened_by = 'operator'))
 ORDER BY a.last_at NULLS FIRST, s.last_seen DESC, s.id
 LIMIT $3
