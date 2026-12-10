-- invalid_indexes: a CREATE INDEX CONCURRENTLY that fails leaves an invalid index behind. Postgres
-- keeps writing to it and never reads it, and IF NOT EXISTS makes every rerun skip it. From
-- 2026-11-17 to 2026-11-24 idx_request_deltas_session_request was invalid after the session_id
-- index it replaced had been dropped, so every lookup of requests.deltas by session read the
-- whole table and deleting one session took 9 s. This check reports every invalid index.
INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params) VALUES
('invalid_indexes', 'capture_db', 'regular',
 'Every index in the capture database is valid: a failed concurrent build is rebuilt, not left in place',
 'sql',
 $q$SELECT 'schema'::text AS scope,
       'invalid index: ' || i.indexrelid::regclass::text AS resource,
       jsonb_build_object(
           'index', i.indexrelid::regclass::text,
           'table', i.indrelid::regclass::text,
           'index_size', pg_size_pretty(pg_relation_size(i.indexrelid)),
           'table_size', pg_size_pretty(pg_total_relation_size(i.indrelid)),
           'definition', pg_get_indexdef(i.indexrelid),
           'remedy', 'REINDEX INDEX CONCURRENTLY ' || i.indexrelid::regclass::text
       ) AS evidence
  FROM pg_index i
 WHERE NOT i.indisvalid
   AND $1 IS NOT NULL
 ORDER BY resource
 LIMIT 200$q$,
 '{}')
