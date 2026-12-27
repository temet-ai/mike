-- How often holding a lesson back was right, by week: right when what the lesson is about did not come up.
-- Read from the held lessons that were sent anyway by a draw, each weighed by its chance of being drawn.
-- Only lessons that could have shown either answer count. one_sided counts the others that answered.
-- A lesson of stage 'model_need' was chosen, so there was no hold that could have been right.
SELECT date_trunc('week', d.drawn_at AT TIME ZONE 'UTC')::date AS week, d.stage, count(*) AS holds,
       count(*) FILTER (WHERE d.drawn) AS drawn, count(l.exposed_at) AS exposed,
       count(*) FILTER (WHERE g.both_ways AND g.applicable IS NOT NULL) AS settled,
       count(*) FILTER (WHERE g.both_ways AND NOT g.applicable) AS was_right,
       count(*) FILTER (WHERE NOT g.both_ways AND g.applicable IS NOT NULL) AS one_sided,
       sum(1 / d.chance) FILTER (WHERE g.both_ways AND NOT g.applicable)
           / sum(1 / d.chance) FILTER (WHERE g.both_ways AND g.applicable IS NOT NULL) AS right_rate
  FROM decisions.lesson_draws d
  LEFT JOIN decisions.let_through_lessons l ON l.draw_id = d.id
  LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = l.supplied_item_id
  LEFT JOIN decisions.attempt_requests asked_for ON asked_for.attempt_id = d.attempt_id
  LEFT JOIN requests.requests r ON r.id = asked_for.request_id
 WHERE d.stage NOT IN ('legacy', 'model_need') AND d.chance > 0 AND d.drawn_at >= $1
   AND NOT eval.is_excluded(d.session_id, r.operator_turn_id)
 GROUP BY 1, d.stage
 ORDER BY 1 DESC, d.stage
