-- corrections_without_result was created through POST /api/wright/checks on 2026-11-25 and lived
-- only in the capture DB, at cadence 'regular' (every 5-minute pass, about 288 runs a day). Each
-- run read about 425,000 shared blocks (3.3 GB of buffers) for 2 rows, so slow_queries reported
-- Wright's own check (problem 93016, queryid 6482764673049660488, follow-up 34 / #475).
--
-- EXPLAIN (ANALYZE, BUFFERS) on 2026-11-29 put 408,000 of those blocks in `reached`, not in
-- memory.lesson_eligible_corrections_v (13,900 blocks). `reached` is used once, so Postgres
-- inlined it into the NOT EXISTS of `stopped` and ran its three EXISTS probes (supplied_items,
-- lesson_injections, lesson_routes) over the whole family for each of the 307 lessons: 76,658
-- probes of supplied_items alone. Materialised, it runs once: 20,200 blocks in 24 ms instead of
-- 425,000 in 220 ms, with the same two rows.
--
-- The check counts lessons from corrections settled 2 to 14 days ago, an input that moves a few
-- times a day, so it now runs on the daily pass. The check's definition now lives here.
SET LOCAL lock_timeout = '10s';

INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, impact) VALUES
('corrections_without_result', 'workers', 'daily',
 'A lesson made from a correction reaches a session or a standing file within 2 days, or the operator rejected it, and every eligible correction was looked at.',
 'sql',
 $q$WITH c AS MATERIALIZED (
    SELECT v.verdict_id
      FROM memory.lesson_eligible_corrections_v v
     WHERE v.created_at >= now() - make_interval(days => ($1->>'window_days')::int)
       AND v.created_at < now() - make_interval(days => ($1->>'settle_days')::int)
),
p AS MATERIALIZED (
    SELECT c.verdict_id, e.lesson_id, e.id
      FROM c LEFT JOIN memory.lesson_proposal_evidence e ON e.verdict_id = c.verdict_id
),
l AS MATERIALIZED (SELECT DISTINCT lesson_id AS id FROM p WHERE lesson_id IS NOT NULL),
fam AS MATERIALIZED (
    SELECT id AS root, id FROM l
    UNION
    SELECT l.id, r.from_lesson_id
      FROM l
      JOIN memory.lesson_relations r ON r.to_lesson_id = l.id
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code IN ('supersedes', 'refines')
    UNION
    SELECT l.id, x.duplicate_of_id
      FROM l JOIN memory.lessons x ON x.id = l.id
     WHERE x.duplicate_of_id IS NOT NULL
),
reached AS MATERIALIZED (
    SELECT DISTINCT f.root
      FROM fam f
     WHERE EXISTS (SELECT 1 FROM memory.supplied_items s WHERE s.lesson_id = f.id)
        OR EXISTS (SELECT 1 FROM memory.lesson_injections i WHERE i.lesson_id = f.id)
        OR EXISTS (SELECT 1 FROM memory.lesson_routes r WHERE r.lesson_id = f.id)
),
stopped AS (
    SELECT x.id,
           CASE WHEN ar.code IS NOT NULL THEN 'archived (' || ar.code || ') before reaching a session'
                WHEN st.code = 'raw' THEN 'still a candidate'
                ELSE 'active but never given to a session' END AS why
      FROM l
      JOIN memory.lessons x ON x.id = l.id
      JOIN memory.lesson_stages st ON st.id = x.stage_id
      LEFT JOIN memory.lesson_archived_reasons ar ON ar.id = x.archived_reason_id
     WHERE NOT EXISTS (SELECT 1 FROM reached r WHERE r.root = x.id)
       AND ar.code IS DISTINCT FROM 'operator'
)
SELECT 'night_work'::text AS scope, ('lessons from corrections: ' || s.why)::text AS resource,
       jsonb_build_object('lessons', count(*), 'of_lessons', (SELECT count(*) FROM l),
                          'newest_lesson_id', max(s.id), 'window_days', ($1->>'window_days')::int) AS evidence
  FROM stopped s
 GROUP BY s.why
HAVING count(*) >= ($1->>'min_lessons')::int
UNION ALL
SELECT 'night_work', 'corrections the lesson proposer never looked at',
       jsonb_build_object('corrections', count(*), 'newest_verdict_id', max(p.verdict_id))
  FROM p WHERE p.id IS NULL
HAVING count(*) >= ($1->>'min_lessons')::int$q$,
 '{"window_days": 14, "settle_days": 2, "min_lessons": 10}', 8)
ON CONFLICT (name) DO UPDATE
   SET cadence = EXCLUDED.cadence,
       query = EXCLUDED.query,
       params = EXCLUDED.params || wright.checks.params,
       updated_at = now();
