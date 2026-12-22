-- Lists the tables and sequences that were written since this database was cloned or last restored.
-- The answer is null when restoring them would not give the next test what a new clone shows: after
-- a change to the schema or a setting, after a VACUUM or ANALYZE, or once a table has outgrown the
-- ten pages the planner assumes for a table it knows nothing about.
--
-- No other login may be open: a backend publishes its change counters when it exits.
WITH relations AS MATERIALIZED (
    SELECT c.oid, c.relkind, c.relname, c.relnamespace,
           pg_stat_get_tuples_inserted(c.oid) + pg_stat_get_tuples_updated(c.oid)
               + pg_stat_get_tuples_deleted(c.oid) > 0 AS changed
      FROM pg_class c
     WHERE c.relkind IN ('r', 'm', 'S') AND NOT c.relisshared
), used AS MATERIALIZED (
    SELECT oid, relkind, relname, relnamespace FROM relations
     WHERE oid >= 16384
       AND CASE relkind WHEN 'S' THEN pg_stat_get_blocks_fetched(oid) > 0 ELSE changed END
)
SELECT CASE WHEN EXISTS (SELECT FROM relations WHERE oid < 16384 AND changed)
              OR EXISTS (SELECT FROM relations
                          WHERE oid >= 16384
                            AND pg_stat_get_vacuum_count(oid) + pg_stat_get_autovacuum_count(oid)
                                + pg_stat_get_analyze_count(oid)
                                + pg_stat_get_autoanalyze_count(oid) > 0)
              OR EXISTS (SELECT FROM used
                          WHERE relkind <> 'S' AND pg_relation_size(oid) >= 10 * 8192)
              OR EXISTS (SELECT FROM pg_db_role_setting s JOIN pg_database d ON d.oid = s.setdatabase
                          WHERE d.datname = current_database())
            THEN NULL
            ELSE ARRAY(SELECT format('%I.%I', n.nspname, u.relname)
                         FROM used u JOIN pg_namespace n ON n.oid = u.relnamespace)
       END
