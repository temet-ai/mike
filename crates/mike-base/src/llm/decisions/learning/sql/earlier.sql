SELECT a.digest, a.model, made.learned_from,
       EXISTS (SELECT 1 FROM decisions.learning_activations out
                WHERE out.previous_id = a.id
                  AND out.cause NOT IN ('better', 'faster')) AS was_taken_out,
       decisions.learning_proof_changed(a.id) AS proof_changed
  FROM decisions.learning_artifacts a
  LEFT JOIN LATERAL (
        SELECT r.train_ids || r.calibration_ids AS learned_from
          FROM decisions.learning_runs r
         WHERE r.artifact_id = a.id
         ORDER BY r.id
         LIMIT 1) made ON true
 WHERE a.id = $1
