-- Four statements ran over their time budget (#1183). This migration covers two of the causes.
--
-- mike's connections set plan_cache_mode = force_custom_plan, which also makes Postgres plan the body
-- of an SQL function again on every call. The three functions below are called once per row and are
-- never inlined, so most of their time went to planning. The setting on the function holds for its
-- body and for the functions it calls. CREATE OR REPLACE FUNCTION drops it: a later migration that
-- replaces one of the three sets it again, and a test in mike-base checks that.
SET LOCAL lock_timeout = '5s';

ALTER FUNCTION decisions.is_typed_by_the_operator(bigint) SET plan_cache_mode = 'auto';
ALTER FUNCTION decisions.learning_example_stands(bigint) SET plan_cache_mode = 'auto';
ALTER FUNCTION decisions.learning_call(text, text, text, text, timestamptz, boolean)
    SET plan_cache_mode = 'auto';

-- Same columns and counts as before. The two chunk tables are counted per turn and model, and per
-- embedding state, before anything is joined to them.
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
       c.rows_total, c.rows_other_model, c.rows_owed
  FROM record r
 CROSS JOIN LATERAL (
       SELECT coalesce(sum(k.chunks), 0)::bigint AS rows_total,
              coalesce(sum(k.chunks) FILTER (WHERE k.embedding_model IS DISTINCT FROM r.model), 0)::bigint
                  AS rows_other_model,
              coalesce(sum(k.chunks) FILTER (
                  WHERE k.embedding_model IS DISTINCT FROM r.model
                    AND EXISTS (
                          SELECT 1
                            FROM memory.operator_turns t
                           WHERE t.id = k.turn_id
                             AND t.closed_at IS NOT NULL
                             AND (t.opened_by IS NULL OR t.opened_by = 'operator'))), 0)::bigint
                  AS rows_owed
         FROM (SELECT turn_id, embedding_model, count(*) AS chunks
                 FROM memory.operator_turn_chunks
                GROUP BY turn_id, embedding_model) k) c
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
       coalesce(sum(c.chunks), 0)::bigint,
       coalesce(sum(c.chunks) FILTER (WHERE cardinality(r.knowledge_model_keys) > 0
                                        AND e.model_key <> ALL (r.knowledge_model_keys)), 0)::bigint,
       coalesce(sum(c.chunks) FILTER (WHERE cardinality(r.knowledge_model_keys) > 0
                                        AND e.model_key <> ALL (r.knowledge_model_keys)), 0)::bigint
  FROM record r
  LEFT JOIN memory.knowledge_embedding_state e ON e.completed_at IS NOT NULL
  LEFT JOIN (SELECT state_id, count(*) AS chunks
               FROM memory.knowledge_embedding_chunks
              GROUP BY state_id) c ON c.state_id = e.id
 GROUP BY r.model, r.first_seen_at;
