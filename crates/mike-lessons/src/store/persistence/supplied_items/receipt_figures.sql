-- What the sessions' own calls settled, and why the rest is open, per kind, route and source.
SELECT i.item_kind, i.route, coalesce(i.chance, 1) < 1 AS sampled,
       coalesce(g.source, 'none') AS source,
       coalesce(g.verdict, g.unsettled, 'waiting') AS state, g.verdict IS NOT NULL AS settled,
       count(*) AS supplies, count(DISTINCT i.session_id) AS sessions,
       count(g.exposed_at) AS exposed, count(*) FILTER (WHERE g.applicable) AS applied,
       count(*) FILTER (WHERE g.accessed) AS accessed
  FROM memory.supplied_items i
  LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
 WHERE i.supplied_at >= $1
 GROUP BY 1, 2, 3, 4, 5, 6
 ORDER BY 1, 2, 3, 7 DESC, 4, 5
