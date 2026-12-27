SELECT DISTINCT ON (r.commit_sha)
       r.commit_sha AS sha,
       r.state,
       r.answers,
       COALESCE(f.run_id, '') AS run_id
  FROM decisions.records r
  LEFT JOIN launch.fleets f ON f.id = r.fleet_run_id
 WHERE r.point = 'fleet_commit_message'
   AND r.mode = 'on'
   AND r.commit_sha = ANY ($1)
   AND r.question_set = $2
   AND r.state <> '{}'::jsonb
 ORDER BY r.commit_sha, r.id DESC
