SELECT d.source_ref, d.data->>'class' AS "class!"
  FROM memory.dossier_entries d
 WHERE d.session_id = ANY($1)
   AND d.kind = 'directive'
 GROUP BY d.source_ref, d.data->>'class'
HAVING bool_and(d.data ? 'decided_by')
