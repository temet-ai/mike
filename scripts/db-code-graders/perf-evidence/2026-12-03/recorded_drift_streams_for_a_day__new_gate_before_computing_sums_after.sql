SELECT stream FROM eval.embedding_drift
 WHERE day = DATE '2026-12-01'
   AND embedder_key = (SELECT embedder_key FROM memory.semantic_embedders WHERE status = 'current' ORDER BY id DESC LIMIT 1)
   AND drift_version = 'drift-v1';
