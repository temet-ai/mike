SELECT s.id
  FROM sessions.sessions s
 WHERE s.last_seen >= $1
   AND COALESCE(s.kind, 'unknown') = ANY($2)
   AND EXISTS (SELECT 1
                 FROM memory.dossier_entries d
                 JOIN memory.operator_turns t ON t.id = d.operator_turn_id
                 JOIN memory.turn_facts f ON f.operator_turn_id = t.id
                WHERE d.session_id = s.id
                  AND d.kind = 'directive'
                  AND d.status = 'open'
                  AND NOT d.data ? 'decided_by'
                  AND f.prompt_kind = 'genuine'
                  AND (t.opened_by IS NULL OR t.opened_by = 'operator'))
 ORDER BY s.last_seen DESC, s.id
 LIMIT $3
