WITH left_over AS (
    SELECT a.id
      FROM wright.actions a
     WHERE a.state IN ('claimed', 'applied')
       AND a.updated_at < now() - make_interval(secs => $1::double precision)
     ORDER BY a.id
     LIMIT $2
       FOR UPDATE SKIP LOCKED
), taken AS (
    UPDATE wright.actions a
       SET fence = a.fence + 1, updated_at = now()
      FROM left_over l
     WHERE a.id = l.id
    RETURNING a.id, a.remedy, a.problem_id, a.episode_id, a.state, a.prior_state, a.effect, a.fence
)
SELECT t.id AS action_id, r.name AS remedy, r.action, r.params, r.max_resources,
       t.problem_id, t.episode_id, p.scope, p.resource, t.state, t.prior_state, t.effect, t.fence
  FROM taken t
  JOIN wright.remedies r ON r.name = t.remedy
  JOIN wright.problems p ON p.id = t.problem_id
 ORDER BY t.id
