WITH missing AS (
    SELECT s.id, se.session_id, se.embedding_model
      FROM memory.session_embeddings se
      JOIN sessions.sessions s ON s.session_uuid = se.session_id
     WHERE se.centroid IS NULL AND se.embedding_model = $1
       AND EXISTS (SELECT 1
                     FROM memory.operator_turns ot
                     JOIN memory.operator_turn_chunks otc ON otc.turn_id = ot.id
                    WHERE ot.session_id = s.id AND otc.embedding_model = $1)
     LIMIT $2
), centroids AS (
    SELECT m.session_id, l2_normalize(avg(otc.chunk_embedding)) AS centroid
      FROM missing m
      JOIN memory.operator_turns ot ON ot.session_id = m.id
      JOIN memory.operator_turn_chunks otc ON otc.turn_id = ot.id
                                          AND otc.embedding_model = m.embedding_model
     GROUP BY m.session_id
)
UPDATE memory.session_embeddings se
   SET centroid = c.centroid
  FROM centroids c
 WHERE se.session_id = c.session_id AND se.embedding_model = $1 AND se.centroid IS NULL
