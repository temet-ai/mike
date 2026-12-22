SELECT DISTINCT ON (i.effective_at, i.operator_turn_id)
       i.embedding::real[] AS "embedding!: Vec<f32>"
  FROM memory.semantic_items i
  JOIN sessions.sessions s ON s.id = i.session_id
 WHERE s.session_uuid = $1
   AND i.kind = 'turn_prompt'
   AND i.embedder_key = $2
   AND i.embedding IS NOT NULL
 ORDER BY i.effective_at DESC, i.operator_turn_id DESC, i.id DESC
 LIMIT $3
