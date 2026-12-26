-- Fleets that are at work and set another mode than on, for the whole fleet or for one kind of worker.
WITH open AS (
    SELECT f.slug, f.definition FROM launch.fleets f
     WHERE f.finished_at IS NULL AND f.state <> 'draft'
       AND f.updated_at >= now() - interval '28 days'
),
set_modes AS (
    SELECT o.slug, NULL::text AS worker, o.definition -> 'decisions' AS modes FROM open o
    UNION ALL
    SELECT o.slug, w.key, w.value -> 'decisions'
      FROM open o, jsonb_each(CASE WHEN jsonb_typeof(o.definition -> 'workers') = 'object'
                                   THEN o.definition -> 'workers' ELSE '{}'::jsonb END) w
)
SELECT 'fleet_' || m.key AS point, s.slug AS fleet, s.worker, m.value AS mode
  FROM set_modes s,
       jsonb_each_text(CASE WHEN jsonb_typeof(s.modes) = 'object' THEN s.modes ELSE '{}'::jsonb END) m
 WHERE m.value <> 'on'
 ORDER BY 1, 2, 3 NULLS FIRST
