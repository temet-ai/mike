UPDATE memory.dossier_entries d
   SET data = CASE WHEN x.withdrawn
                   THEN (d.data - 'polarity') || jsonb_build_object('read_as', d.data->'polarity')
                   ELSE d.data END
              || jsonb_build_object('decided_by', x.data->'decided_by'),
       status = CASE WHEN x.withdrawn THEN 'withdrawn' ELSE d.status END,
       closed_at = CASE WHEN x.withdrawn THEN d.effective_at ELSE d.closed_at END,
       close_recorded_at = CASE WHEN x.withdrawn THEN COALESCE(d.close_recorded_at, now())
                                ELSE d.close_recorded_at END,
       closed_by = CASE WHEN x.withdrawn THEN d.source_ref ELSE d.closed_by END
  FROM jsonb_to_recordset($1::jsonb) AS x(dedup_key text, data jsonb, withdrawn boolean)
 WHERE d.kind = 'directive'
   AND d.dedup_key = x.dedup_key
   AND x.data ? 'decided_by'
   AND NOT d.data ? 'decided_by'
