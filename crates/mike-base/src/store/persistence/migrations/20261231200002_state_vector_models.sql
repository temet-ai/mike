-- One row per vector table: how many rows carry a model other than the model of record, and how
-- many of those a reader or a rebuild still reaches (rows_owed). Rows no reader reaches (archived
-- or superseded semantic items, agent-opened turn chunks) are cleanup and owe nothing. Read by the
-- vector_models health fact and the Wright check vector_rows_off_record (#704).
CREATE OR REPLACE VIEW state.vector_models AS
WITH record AS (
    SELECT model, embedder_key, knowledge_model_keys, first_seen_at
      FROM memory.semantic_embedders
     WHERE status = 'current'
)
SELECT 'memory.lessons'::text AS table_name, r.model AS record_model, r.first_seen_at AS record_since,
       count(l.id) FILTER (WHERE l.embedding IS NOT NULL) AS rows_total,
       count(l.id) FILTER (WHERE l.embedding IS NOT NULL AND l.embedding_model IS DISTINCT FROM r.model)
           AS rows_other_model,
       count(l.id) FILTER (WHERE l.embedding IS NOT NULL AND l.embedding_model IS DISTINCT FROM r.model
                             AND l.archived_at IS NULL
                             AND (l.expires_at IS NULL OR l.expires_at > now())
                             AND s.code IN ('daily', 'long_term')) AS rows_owed
  FROM record r
  LEFT JOIN memory.lessons l ON true
  LEFT JOIN memory.lesson_stages s ON s.id = l.stage_id
 GROUP BY r.model, r.first_seen_at
UNION ALL
SELECT 'memory.operator_turn_chunks', r.model, r.first_seen_at,
       count(c.id),
       count(c.id) FILTER (WHERE c.embedding_model IS DISTINCT FROM r.model),
       count(c.id) FILTER (WHERE c.embedding_model IS DISTINCT FROM r.model
                             AND t.closed_at IS NOT NULL
                             AND (t.opened_by IS NULL OR t.opened_by = 'operator'))
  FROM record r
  LEFT JOIN memory.operator_turn_chunks c ON true
  LEFT JOIN memory.operator_turns t ON t.id = c.turn_id
 GROUP BY r.model, r.first_seen_at
UNION ALL
SELECT 'memory.semantic_items', r.model, r.first_seen_at,
       count(i.id),
       count(i.id) FILTER (WHERE i.embedder_key IS DISTINCT FROM r.embedder_key),
       0::bigint
  FROM record r
  LEFT JOIN memory.semantic_items i ON true
 GROUP BY r.model, r.first_seen_at
UNION ALL
SELECT 'memory.session_embeddings', r.model, r.first_seen_at,
       count(e.embedding_model),
       count(e.embedding_model) FILTER (WHERE e.embedding_model IS DISTINCT FROM r.model),
       count(e.embedding_model) FILTER (WHERE e.embedding_model IS DISTINCT FROM r.model)
  FROM record r
  LEFT JOIN memory.session_embeddings e ON true
 GROUP BY r.model, r.first_seen_at
UNION ALL
SELECT 'memory.project_embeddings', r.model, r.first_seen_at,
       count(e.embedding_model),
       count(e.embedding_model) FILTER (WHERE e.embedding_model IS DISTINCT FROM r.model),
       count(e.embedding_model) FILTER (WHERE e.embedding_model IS DISTINCT FROM r.model)
  FROM record r
  LEFT JOIN memory.project_embeddings e ON true
 GROUP BY r.model, r.first_seen_at
UNION ALL
SELECT 'memory.knowledge_embedding_chunks', r.model, r.first_seen_at,
       count(c.state_id),
       count(c.state_id) FILTER (WHERE cardinality(r.knowledge_model_keys) > 0
                                   AND e.model_key <> ALL (r.knowledge_model_keys)),
       count(c.state_id) FILTER (WHERE cardinality(r.knowledge_model_keys) > 0
                                   AND e.model_key <> ALL (r.knowledge_model_keys))
  FROM record r
  LEFT JOIN memory.knowledge_embedding_state e ON e.completed_at IS NOT NULL
  LEFT JOIN memory.knowledge_embedding_chunks c ON c.state_id = e.id
 GROUP BY r.model, r.first_seen_at;

COMMENT ON VIEW state.vector_models IS
    'Per vector table: rows on a model other than the model of record (memory.semantic_embedders status current), and rows_owed, those a reader or rebuild still reaches. Read by the vector_models health fact and the Wright check vector_rows_off_record.';
