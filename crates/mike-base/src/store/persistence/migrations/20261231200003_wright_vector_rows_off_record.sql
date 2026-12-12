-- vector_rows_off_record: a vector table holds rows a reader or rebuild still reaches that were
-- written by a model other than the model of record, longer than one sweep after the record
-- changed. Reads state.vector_models, the same view the vector_models health fact reads (#704).
INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params) VALUES
('vector_rows_off_record', 'capture_db', 'regular',
 'Every vector a reader or rebuild reaches was written by the embedding model of record; rows from another model are re-embedded within one sweep of a model change',
 'sql',
 $q$SELECT 'vector_model'::text AS scope,
       v.table_name AS resource,
       jsonb_build_object(
           'record_model', v.record_model,
           'record_since', v.record_since,
           'rows_total', v.rows_total,
           'rows_other_model', v.rows_other_model,
           'rows_owed', v.rows_owed
       ) AS evidence
  FROM state.vector_models v
 WHERE v.rows_owed > 0
   AND v.record_since < now() - make_interval(mins => ($1->>'sweep_minutes')::int)
 ORDER BY v.rows_owed DESC, v.table_name
 LIMIT 200$q$,
 '{"sweep_minutes": 15}'::jsonb)
ON CONFLICT (name) DO NOTHING;
