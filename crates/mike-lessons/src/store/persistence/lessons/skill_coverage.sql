WITH opened AS (
    SELECT i.project_id, i.folder, max(i.lesson_watermark) AS watermark
      FROM memory.skill_installs i
     WHERE i.retired_at IS NULL
       AND EXISTS (SELECT 1
                     FROM memory.skill_live_outcomes o
                    WHERE o.project_id = i.project_id AND o.folder = i.folder AND o.loads > 0)
     GROUP BY i.project_id, i.folder
), topiced AS (
    SELECT l.id, l.project_id, l.agent_id, l.topic, pl.code AS placement,
           coalesce(nullif(left(btrim(regexp_replace(lower(l.topic), '[^a-z0-9]+', '-', 'g'), '-'), 40), ''), 'project') AS topic_slug,
           coalesce(nullif(left(btrim(regexp_replace(lower(coalesce(nullif(a.name, ''), l.agent_id::text)), '[^a-z0-9]+', '-', 'g'), '-'), 40), ''), 'project') AS agent_slug
      FROM memory.lessons l
      LEFT JOIN memory.lesson_placements pl ON pl.id = l.placement_id
      LEFT JOIN agents.agents a ON a.id = l.agent_id
     WHERE l.archived_at IS NULL AND l.topic IS NOT NULL
)
SELECT t.id AS "id!"
  FROM topiced t
  LEFT JOIN memory.lesson_placement_reviews written ON written.lesson_id = t.id AND written.decision = 'accepted'
 WHERE t.placement = 'nowhere'
    OR (t.placement IN ('rule', 'agent') AND written.lesson_id IS NOT NULL)
UNION
SELECT t.id
  FROM topiced t
  JOIN opened ON opened.project_id = t.project_id
 WHERE (t.placement IS NULL OR t.placement = 'skill')
   AND t.topic NOT LIKE 'shared:%'
   AND t.topic NOT LIKE 'verifier:%'
   AND t.id <= opened.watermark
   AND (opened.folder = t.topic_slug
        OR (t.agent_id IS NOT NULL
            AND opened.folder = left(t.topic_slug || '-' || t.agent_slug, 63)))
