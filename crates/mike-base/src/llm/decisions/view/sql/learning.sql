-- $3: the variant of the lesson selector, which has fits of its own. The shared trainer only compares it.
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
),
lesson_fit AS (
    SELECT 'lesson_supply' AS point, f.fitted_at AS finished_at, came.said AS reason, came.result AS decision
      FROM memory.lesson_selection_fits f
      JOIN memory.lesson_fit_results came ON came.fit_id = f.id
     WHERE 'lesson_supply' = ANY($2)
     ORDER BY f.id DESC LIMIT 1
),
last_run AS (
    SELECT DISTINCT ON (point) point, finished_at, decision, reason
      FROM (SELECT point, finished_at, decision, reason
              FROM decisions.learning_runs WHERE point = ANY($2) AND variant <> $3
            UNION ALL
            SELECT point, finished_at, decision, reason FROM lesson_fit) runs
     ORDER BY point, finished_at DESC
),
last_change AS (
    SELECT DISTINCT ON (point) point, taken_out, reason
      FROM (SELECT point, activated_at AS at, artifact_id IS NULL AS taken_out, reason
              FROM decisions.learning_activations WHERE point = ANY($2)
            UNION ALL
            SELECT 'lesson_supply', coalesce(taken_back_at, came.in_use_from),
                   taken_back_at IS NOT NULL, coalesce(taken_back_why, reason)
              FROM memory.lesson_selection_fits f
              JOIN memory.lesson_fit_results came ON came.fit_id = f.id
             WHERE 'lesson_supply' = ANY($2) AND decision = 'activated'
               AND NOT EXISTS (SELECT 1 FROM memory.lesson_selection_fits newer
                                WHERE newer.compared_with_id = f.id AND newer.decision = 'activated')) changes
     ORDER BY point, at DESC
)
SELECT p.point, coalesce(c.examples, 0) AS examples, coalesce(c.groups, 0) AS groups,
       coalesce(c.checked, 0) AS checked, coalesce(c."right", 0) AS "right",
       r.finished_at AS last_fit_at, r.decision AS last_fit_decision, r.reason AS last_fit_reason,
       CASE WHEN g.taken_out THEN g.reason END AS taken_out_why
  FROM unnest($2::text[]) AS p(point)
  LEFT JOIN counted c USING (point)
  LEFT JOIN last_run r USING (point)
  LEFT JOIN last_change g USING (point)
