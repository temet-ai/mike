SELECT f.artifact_id, f.activated_at,
       CASE WHEN f.cause IN ('better', 'faster') THEN f.previous_id END AS fallback_id,
       a.model,
       made.learned_from,
       made.metrics -> 'compared' AS test,
       (SELECT count(*) FROM decisions.learning_loads l
         WHERE l.artifact_id = f.artifact_id AND l.status = 'corrupt') AS corrupt_on,
       decisions.learning_proof_changed(f.artifact_id) AS proof_changed
  FROM decisions.learning_in_force f
  JOIN decisions.learning_artifacts a ON a.id = f.artifact_id
  LEFT JOIN LATERAL (
        SELECT r.train_ids || r.calibration_ids AS learned_from, r.metrics
          FROM decisions.learning_runs r
         WHERE r.artifact_id = f.artifact_id
         ORDER BY r.id
         LIMIT 1) made ON true
 WHERE f.point = $1 AND f.variant = $2 AND f.axis = $3
