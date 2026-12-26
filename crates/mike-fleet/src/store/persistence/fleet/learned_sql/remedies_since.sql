WITH decided AS MATERIALIZED (
    SELECT d.id, d.run_id, d.occurred_at,
           d.payload ->> 'problem_id' AS problem_id,
           d.payload ->> 'decision' AS decision,
           o.payload ->> 'trigger' AS trigger_name,
           o.task
      FROM launch.fleet_events d
      JOIN launch.fleet_events o
        ON o.run_id = d.run_id
       AND o.kind = 'problem_opened'
       AND o.payload ->> 'problem_id' = d.payload ->> 'problem_id'
     WHERE d.kind = 'problem_decided'
       AND d.occurred_at >= $1
)
SELECT d.id AS "event_id!",
       d.run_id AS "run_id!",
       d.occurred_at AS "decided_at!",
       d.problem_id AS "problem_id!",
       d.decision AS "decision!",
       again.id AS "again_id?",
       again.occurred_at AS "again_at?",
       (d.decision = 'rerun_targeted' AND EXISTS (
            SELECT 1 FROM launch.fleet_events c
             WHERE c.run_id = d.run_id
               AND c.kind = 'check_finished'
               AND c.occurred_at > d.occurred_at
               AND c.occurred_at < again.occurred_at)
        OR d.decision = 'patch_definition' AND EXISTS (
            SELECT 1 FROM launch.fleet_events p
             WHERE p.run_id = d.run_id
               AND p.kind = 'plan_versioned'
               AND p.occurred_at > d.occurred_at
               AND p.occurred_at < again.occurred_at)
        OR d.decision = 'new_task' AND EXISTS (
            SELECT 1 FROM launch.fleet_events l
             WHERE l.run_id = d.run_id
               AND l.kind = 'commit_landed'
               AND l.task IS DISTINCT FROM d.task
               AND l.occurred_at > d.occurred_at
               AND l.occurred_at < again.occurred_at)) IS TRUE AS "was_done!",
       r.state AS "state?",
       r.answers -> 'action' ->> 'choice' AS "answer?"
  FROM decided d
  LEFT JOIN LATERAL (
        SELECT a.id, a.occurred_at
          FROM launch.fleet_events a
         WHERE a.run_id = d.run_id
           AND a.kind = 'problem_opened'
           AND a.payload ->> 'trigger' = d.trigger_name
           AND a.task IS NOT DISTINCT FROM d.task
           AND a.occurred_at > d.occurred_at
         ORDER BY a.occurred_at, a.id
         LIMIT 1
       ) again ON true
  LEFT JOIN LATERAL (
        SELECT NULLIF(x.state, '{}'::jsonb) AS state, x.answers
          FROM decisions.records x
         WHERE x.point = 'problem_solver'
           AND x.mode = 'on'
           AND x.composed -> 'verdict' ->> 'problem_id' = d.problem_id
         ORDER BY x.id DESC
         LIMIT 1
       ) r ON true
 ORDER BY d.id
