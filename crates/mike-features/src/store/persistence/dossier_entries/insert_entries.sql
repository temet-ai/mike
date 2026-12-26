INSERT INTO memory.dossier_entries
        (session_id, operator_turn_id, kind, data, source, source_ref, dedup_key,
         extractor_version, effective_at, status, closed_at, close_recorded_at, closed_by)
 SELECT x.session_id, x.operator_turn_id, x.kind, x.data, 'capture', x.source_ref, x.dedup_key,
        x.extractor_version, x.effective_at,
        CASE WHEN x.withdrawn THEN 'withdrawn' ELSE 'open' END,
        CASE WHEN x.withdrawn THEN x.effective_at END,
        CASE WHEN x.withdrawn THEN now() END,
        CASE WHEN x.withdrawn THEN x.source_ref END
   FROM jsonb_to_recordset($1::jsonb) AS x(
        session_id bigint, operator_turn_id bigint, kind text, data jsonb,
        source_ref text, dedup_key text, extractor_version text, effective_at timestamptz,
        withdrawn boolean)
 ON CONFLICT (kind, dedup_key) DO NOTHING
