SELECT min(i.ready_at) AS "next_ready_at"
  FROM memory.knowledge_items i
  JOIN memory.knowledge_kinds k ON k.kind = i.kind AND k.enabled
 WHERE i.needs_embedding;
