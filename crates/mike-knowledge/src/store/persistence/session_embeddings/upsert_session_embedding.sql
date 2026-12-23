WITH chunks AS (
    SELECT l2_normalize(avg(otc.chunk_embedding)) AS centroid
      FROM sessions.sessions s
      JOIN memory.operator_turns ot ON ot.session_id = s.id
      JOIN memory.operator_turn_chunks otc ON otc.turn_id = ot.id
     WHERE s.session_uuid = $1 AND otc.embedding_model = $3
)
INSERT INTO memory.session_embeddings
    (session_id, embedding, embedding_model, source, chunk_count,
     source_updated_at, embedded_at, centroid)
SELECT $1, $2::text::vector, $3, $4, $5, $6, now(), c.centroid
  FROM chunks c
ON CONFLICT (session_id) DO UPDATE
   SET embedding          = EXCLUDED.embedding,
       embedding_model    = EXCLUDED.embedding_model,
       source             = EXCLUDED.source,
       chunk_count        = EXCLUDED.chunk_count,
       source_updated_at  = EXCLUDED.source_updated_at,
       embedded_at        = EXCLUDED.embedded_at,
       centroid           = EXCLUDED.centroid
