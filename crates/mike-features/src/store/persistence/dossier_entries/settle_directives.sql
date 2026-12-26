UPDATE memory.dossier_entries d
   SET data = (d.data - 'polarity' - 'read_as' - 'withheld') || x.data,
       status = CASE WHEN x.withdrawn THEN 'withdrawn'
                     WHEN d.status = 'withdrawn' THEN 'open'
                     ELSE d.status END,
       closed_at = CASE WHEN x.withdrawn THEN d.effective_at
                        WHEN d.status <> 'withdrawn' THEN d.closed_at END,
       close_recorded_at = CASE WHEN x.withdrawn THEN COALESCE(d.close_recorded_at, now())
                                WHEN d.status <> 'withdrawn' THEN d.close_recorded_at END,
       closed_by = CASE WHEN x.withdrawn THEN d.source_ref
                        WHEN d.status <> 'withdrawn' THEN d.closed_by END
  FROM jsonb_to_recordset($1::jsonb) AS x(dedup_key text, data jsonb, withdrawn boolean)
 WHERE d.kind = 'directive'
   AND d.dedup_key = x.dedup_key
   AND x.data ? 'decided_by'
   AND (NOT d.data ? 'decided_by'
        OR (d.status = 'withdrawn' AND x.data->>'polarity' = 'forbid'))
