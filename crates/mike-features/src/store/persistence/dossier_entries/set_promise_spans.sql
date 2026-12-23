UPDATE memory.dossier_entries d
   SET data = jsonb_set(d.data, '{span}', COALESCE(x.span, 'null'::jsonb))
  FROM jsonb_to_recordset($1::jsonb) AS x(entry_id bigint, span jsonb)
 WHERE d.id = x.entry_id
   AND d.kind = 'promise'
