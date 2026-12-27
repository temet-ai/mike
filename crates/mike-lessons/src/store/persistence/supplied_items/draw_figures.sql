-- The draws of each stage: how many lessons went out, arrived and were settled. Stage 'model_need' could keep
-- a chosen lesson back, every other one could send a held lesson. holds counts all draws of the stage.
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
