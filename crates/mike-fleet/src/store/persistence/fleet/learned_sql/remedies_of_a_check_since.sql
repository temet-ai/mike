WITH decided AS MATERIALIZED (
    SELECT d.id, d.run_id, d.occurred_at,
           d.payload ->> 'problem_id' AS problem_id,
           d.payload ->> 'decision' AS decision,
           o.payload ->> 'trigger' AS trigger_name,
           o.occurred_at AS opened_at,
           o.task,
           criterion.named
      FROM launch.fleet_events d
      JOIN launch.fleet_events o
        ON o.run_id = d.run_id
       AND o.kind = 'problem_opened'
       AND o.payload ->> 'problem_id' = d.payload ->> 'problem_id'
      JOIN launch.fleets f ON f.run_id = d.run_id
     CROSS JOIN LATERAL (
            SELECT c.value ->> 'check' AS named
              FROM jsonb_each(f.definition -> 'criteria') AS c
             WHERE o.payload ->> 'detail' ~ ('\m' || c.key || '\M')
             ORDER BY length(c.key) DESC, c.key
             LIMIT 1
           ) criterion
     WHERE d.kind = 'problem_decided'
       AND d.occurred_at >= $1
)
SELECT d.id AS event_id,
       d.run_id,
       d.occurred_at AS decided_at,
       d.problem_id,
       d.decision,
       d.named,
       others.decided AS other_remedies,
       CASE WHEN d.decision = 'rerun_targeted' THEN d.occurred_at ELSE acted.at END AS done_at,
       next.opened_at IS NOT NULL AS came_back,
       COALESCE(w.landed, '[]'::jsonb) AS landed,
       COALESCE(c.checks, '[]'::jsonb) AS checks,
       r.state,
       r.question_set AS variant,
       r.answers
  FROM decided d
  LEFT JOIN LATERAL (
        SELECT min(a.occurred_at) AS opened_at
          FROM launch.fleet_events a
         WHERE a.run_id = d.run_id
           AND a.kind = 'problem_opened'
           AND a.payload ->> 'trigger' = d.trigger_name
           AND a.task IS NOT DISTINCT FROM d.task
           AND a.occurred_at > d.occurred_at
       ) next ON true
 CROSS JOIN LATERAL (
        SELECT count(*) AS decided
          FROM launch.fleet_events x
         WHERE x.run_id = d.run_id
           AND x.kind = 'problem_decided'
           AND x.id <> d.id
           AND x.occurred_at > d.opened_at
           AND x.occurred_at < COALESCE(next.opened_at, 'infinity'::timestamptz)
       ) others
 CROSS JOIN LATERAL (
        SELECT min(a.occurred_at) AS at
          FROM launch.fleet_events a
         WHERE a.run_id = d.run_id
           AND a.occurred_at > d.occurred_at
           AND (d.decision = 'patch_definition' AND a.kind = 'plan_versioned'
                OR d.decision = 'new_task' AND a.kind = 'commit_landed' AND a.task IS DISTINCT FROM d.task)
       ) acted
  LEFT JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object('at', l.occurred_at,
                                            'by_the_task', l.task IS NOT DISTINCT FROM d.task)) AS landed
          FROM launch.fleet_events l
         WHERE l.run_id = d.run_id
           AND l.kind = 'commit_landed'
           AND l.occurred_at > d.opened_at
       ) w ON true
  LEFT JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object('receipt', t.id, 'command', t.command,
                                            'exit', t.exit_code, 'at', t.finished_at,
                                            'state', t.state)
                         ORDER BY t.finished_at) AS checks
          FROM launch.tree_checks t
         WHERE split_part(t.run_id, '#', 1) = d.run_id
           AND t.finished_at IS NOT NULL
           AND t.exit_code IS NOT NULL
           AND t.state_after = t.state
       ) c ON true
  LEFT JOIN LATERAL (
        SELECT NULLIF(x.state, '{}'::jsonb) AS state, x.question_set, x.answers
          FROM decisions.records x
         WHERE x.point = 'problem_solver'
           AND x.mode = 'on'
           AND x.composed -> 'verdict' ->> 'problem_id' = d.problem_id
         ORDER BY x.id DESC
         LIMIT 1
       ) r ON true
 WHERE d.named IS NOT NULL
 ORDER BY d.id
