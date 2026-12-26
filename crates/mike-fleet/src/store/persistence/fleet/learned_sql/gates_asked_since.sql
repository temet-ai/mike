SELECT r.commit_sha AS "failed_sha!",
       r.created_at AS "decided_at!",
       r.state AS "state!",
       r.question_set AS "variant!",
       r.questions AS "questions!",
       r.answers,
       COALESCE(f.run_id, '') AS "run_id!",
       COALESCE(g.runs, '[]'::jsonb) AS "runs!: sqlx::types::Json<Vec<GateRun>>"
  FROM decisions.records r
  LEFT JOIN LATERAL (
        SELECT e.run_id, e.checkout, e.detail ->> 'command' AS command
          FROM workspace.change_events e
         WHERE e.kind = 'check'
           AND e.after_sha = r.commit_sha
           AND e.detail ->> 'label' = 'gate'
         ORDER BY e.id DESC
         LIMIT 1
       ) f ON true
  LEFT JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object('sha', e.after_sha, 'passed', (e.detail ->> 'passed')::boolean, 'at', e.at)
                         ORDER BY e.at) AS runs
          FROM workspace.change_events e
         WHERE e.kind = 'check'
           AND e.checkout = f.checkout
           AND e.detail ->> 'label' = 'gate'
           AND e.detail ->> 'command' = f.command
           AND e.detail ->> 'source_verified' = 'true'
           AND e.at > r.created_at - interval '7 days'
       ) g ON true
 WHERE r.point = 'gate_blame'
   AND r.mode = 'on'
   AND r.commit_sha IS NOT NULL
   AND r.created_at >= $1
   AND r.state <> '{}'::jsonb
 ORDER BY r.id
