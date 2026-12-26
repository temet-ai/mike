SELECT s.id
  FROM sessions.sessions s
 WHERE s.last_seen >= $1
   AND COALESCE(s.kind, 'unknown') = ANY($2)
   AND EXISTS (SELECT 1
                 FROM memory.dossier_entries d
                WHERE d.session_id = s.id
                  AND d.kind = 'directive'
                  AND d.status = 'open'
                  AND NOT d.data ? 'decided_by')
 ORDER BY s.last_seen DESC, s.id
 LIMIT $3
