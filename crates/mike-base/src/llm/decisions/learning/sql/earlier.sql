SELECT a.digest, a.model,
       EXISTS (SELECT 1 FROM decisions.learning_activations out
                WHERE out.previous_id = a.id
                  AND out.cause <> 'better') AS was_taken_out
  FROM decisions.learning_artifacts a
 WHERE a.id = $1
