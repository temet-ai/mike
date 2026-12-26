UPDATE memory.dossier_entries d
    SET status = CASE WHEN n.source_ref IS NULL THEN 'open' ELSE 'superseded' END,
        closed_at = n.effective_at,
        close_recorded_at = CASE WHEN n.source_ref IS NULL THEN NULL ELSE now() END,
        closed_by = n.source_ref
   FROM (
        SELECT DISTINCT ON (d.id) d.id, n.effective_at, n.source_ref
          FROM memory.dossier_entries d
          LEFT JOIN memory.dossier_entries n
            ON n.session_id = d.session_id
           AND n.kind = 'directive'
           AND n.status <> 'withdrawn'
           AND n.data->>'class' = d.data->>'class'
           AND n.data->>'polarity' <> d.data->>'polarity'
           AND NOT (n.data->>'polarity' = 'allow' AND n.data ? 'condition')
           AND n.effective_at > d.effective_at
         WHERE d.kind = 'directive'
           AND d.status IN ('open', 'superseded')
           AND d.session_id = ANY($1)
         ORDER BY d.id, n.effective_at, n.id
   ) n
  WHERE d.id = n.id
    AND d.status IN ('open', 'superseded')
    AND d.closed_by IS DISTINCT FROM n.source_ref
