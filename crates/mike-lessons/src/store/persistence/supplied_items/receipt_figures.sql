-- What the sessions' own calls settled, and why the rest is open, per kind, route and source.
-- sampled: a held item that a draw sent. A chosen one that a draw could have kept back ('model_need') is not.
SELECT i.item_kind, i.route, coalesce(i.chance, 1) < 1 AND need.id IS NULL AS sampled,
       coalesce(g.source, 'none') AS source,
       coalesce(g.verdict, g.unsettled, 'waiting') AS state, g.verdict IS NOT NULL AS settled,
       count(*) AS supplies, count(DISTINCT i.session_id) AS sessions,
       count(g.exposed_at) AS exposed, count(*) FILTER (WHERE g.applicable) AS applied,
       count(*) FILTER (WHERE g.accessed) AS accessed
  FROM memory.supplied_items i
  LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
  LEFT JOIN decisions.lesson_draws need
         ON need.attempt_id = i.decision_attempt AND need.lesson_id = i.lesson_id
        AND need.stage = 'model_need'
 WHERE i.supplied_at >= $1
 GROUP BY 1, 2, 3, 4, 5, 6
 ORDER BY 1, 2, 3, 7 DESC, 4, 5
