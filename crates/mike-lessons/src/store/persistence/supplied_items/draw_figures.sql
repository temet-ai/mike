-- The draws that could send a held lesson anyway: how many went out, arrived and were settled.
SELECT d.stage, count(*) AS holds, count(*) FILTER (WHERE d.drawn) AS drawn,
       count(l.supplied_item_id) AS arrived, count(l.exposed_at) AS exposed,
       count(l.verdict) FILTER (WHERE l.writer IN ('session', 'code', 'git')) AS settled,
       count(*) FILTER (WHERE l.verdict = 'used'
                          AND l.writer IN ('session', 'code', 'git')) AS used
  FROM decisions.lesson_draws d
  LEFT JOIN decisions.let_through_lessons l ON l.draw_id = d.id
 WHERE d.drawn_at >= $1
 GROUP BY d.stage
 ORDER BY d.stage
