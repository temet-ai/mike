WITH fresh AS (
    SELECT DISTINCT g.pair_key
      FROM unnest($1::text[]) AS g(pair_key)
     WHERE NOT EXISTS (SELECT 1 FROM projects.pair_samples s WHERE s.pair_key = g.pair_key)
), asked_before AS (
    SELECT i.item_key AS pair_key
      FROM decisions.items i
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = 'project_merge'
     WHERE i.item_key IN (SELECT pair_key FROM fresh)
    UNION
    SELECT 'pair:' || least(s.project_uuid, t.project_uuid) || '/' || greatest(s.project_uuid, t.project_uuid)
      FROM decisions.records r
      JOIN projects.projects s ON s.id = (r.composed -> 'verdict' ->> 'source_project_id')::bigint
      JOIN projects.projects t ON t.id = (r.composed -> 'verdict' ->> 'target_project_id')::bigint
     WHERE r.point = 'project_merge'
    UNION
    SELECT o.pair_key FROM projects.pair_offers o
), drawn AS MATERIALIZED (
    SELECT f.pair_key, f.pair_key NOT IN (SELECT a.pair_key FROM asked_before a) AS takes_part,
           random() < $2 AS is_lucky
      FROM fresh f
)
INSERT INTO projects.pair_samples (pair_key, chance, is_held, held_until)
SELECT d.pair_key, CASE WHEN d.takes_part THEN $2 END, d.takes_part AND d.is_lucky,
       CASE WHEN d.takes_part AND d.is_lucky THEN now() + make_interval(days => $3) END
  FROM drawn d
ON CONFLICT (pair_key) DO NOTHING
