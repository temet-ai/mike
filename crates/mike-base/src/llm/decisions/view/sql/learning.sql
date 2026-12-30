WITH cases AS (
    SELECT e.point, e.variant, e.axis, e.item_key, min(e.group_key) AS group_key,
           max(e.decided_at) AS decided_at, bool_or(e.role = 'fit') AS fits,
           min(e.target) AS target, count(DISTINCT e.target) AS targets,
           min(e.incumbent) AS incumbent
      FROM decisions.learning_evidence e
     WHERE e.point = ANY($2)
     GROUP BY e.point, e.variant, e.axis, e.item_key
),
counted AS (
    SELECT point,
           count(*) FILTER (WHERE fits) AS examples,
           count(DISTINCT group_key) FILTER (WHERE fits) AS groups,
           count(*) FILTER (WHERE targets = 1 AND incumbent IS NOT NULL AND decided_at >= $1) AS checked,
           count(*) FILTER (WHERE targets = 1 AND incumbent = target AND decided_at >= $1) AS "right"
      FROM cases GROUP BY point
)
SELECT p.point, coalesce(c.examples, 0) AS examples, coalesce(c.groups, 0) AS groups,
       coalesce(c.checked, 0) AS checked, coalesce(c."right", 0) AS "right"
  FROM unnest($2::text[]) AS p(point)
  LEFT JOIN counted c USING (point)
