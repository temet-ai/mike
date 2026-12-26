WITH turn AS MATERIALIZED (
    SELECT t.id
      FROM memory.operator_turns t
     WHERE t.id = 2 AND t.session_id = 1 AND t.created_at <= '2025-01-06'::timestamptz
       AND NOT eval.is_excluded(t.session_id, t.id)
), inputs AS (
    SELECT t.id, k.code AS role, k.id AS role_id
      FROM turn t
     CROSS JOIN memory.chunk_roles k
     WHERE k.code IN ('prompt','assistant')
    UNION ALL
    SELECT t.id, 'reply', k.id
      FROM turn
      JOIN requests.requests r ON r.id = 3
      JOIN memory.operator_turns t ON t.id = r.operator_turn_id AND t.start_request_id = r.id
      JOIN memory.chunk_roles k ON k.code = 'prompt'
     WHERE r.session_id = 1 AND t.session_id = 1 AND r.created_at <= '2025-01-06'::timestamptz
       AND NOT eval.is_excluded(t.session_id, t.id)
)
SELECT i.role, array_agg(c.chunk_text ORDER BY c.chunk_idx) AS chunks,
       avg(c.chunk_embedding ORDER BY c.chunk_idx)::text AS vector
  FROM inputs i
  JOIN memory.operator_turn_chunks c ON c.turn_id = i.id AND c.chunk_role_id = i.role_id
 GROUP BY i.role
HAVING bool_and(c.embedding_model = 'embeddinggemma' AND c.embedded_at <= '2025-01-06'::timestamptz)
   AND count(*) = count(c.chunk_embedding) AND count(*) = count(c.embedded_at)
   AND count(*) = count(c.embedding_model) AND count(*) = count(DISTINCT c.chunk_idx)
   AND min(c.chunk_idx) = 0 AND max(c.chunk_idx) + 1 = count(*)
   AND sum(octet_length(c.chunk_text)) <= 65536
UNION ALL
SELECT 'lesson', ARRAY[l.text], l.embedding::text
  FROM turn
  JOIN memory.lessons l ON l.id = 1
 WHERE l.embedding IS NOT NULL AND l.embedding_model = 'embeddinggemma'
   AND l.embedded_at <= '2025-01-06'::timestamptz AND l.retired_at IS NULL AND l.archived_at IS NULL
   AND octet_length(l.text) <= 65536 AND decisions.learning_origin_now('lesson', l.id::text) IS NOT NULL
