-- The caller supplies verified example and turn IDs. Digests only check the
-- words of a role. The reader checks the original chunk boundaries again.
BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL timezone = 'UTC';
SET LOCAL statement_timeout = '5s';
SET LOCAL lock_timeout = '2s';

WITH wanted AS (
    SELECT w.id, w.turn_id, w.prompt, w.assistant, count(*) OVER (PARTITION BY w.id) AS copies
    FROM jsonb_to_recordset(:'wanted'::jsonb)
        AS w(id bigint, turn_id bigint, prompt text, assistant text)
)
SELECT json_build_object('id', w.id, 'vectors', v.by_role)
FROM wanted w
CROSS JOIN LATERAL (
    SELECT json_object_agg(role, chunks ORDER BY role) AS by_role
    FROM (
        SELECT k.code AS role, json_build_object(
            'texts', array_agg(c.chunk_text ORDER BY c.chunk_idx),
            'model', min(c.embedding_model),
            'embedded_at', max(c.embedded_at),
            'mean', avg(c.chunk_embedding ORDER BY c.chunk_idx)::text
        ) AS chunks
        FROM memory.operator_turn_chunks c
        JOIN memory.chunk_roles k ON k.id = c.chunk_role_id
        WHERE c.turn_id = w.turn_id AND k.code IN ('prompt', 'assistant')
        GROUP BY k.code
        HAVING count(*) = count(DISTINCT c.chunk_idx)
           AND min(c.chunk_idx) = 0 AND max(c.chunk_idx) + 1 = count(*)
           AND count(DISTINCT c.embedding_model) = 1 AND count(*) = count(c.embedding_model)
           AND count(*) = count(c.chunk_embedding) AND count(*) = count(c.embedded_at)
           AND count(*) = count(nullif(c.chunk_text, ''))
           AND encode(sha256(convert_to(translate(
                   string_agg(c.chunk_text, '' ORDER BY c.chunk_idx), E' \t\n\r\f\013', ''
               ), 'UTF8')), 'hex') =
               CASE k.code WHEN 'prompt' THEN w.prompt WHEN 'assistant' THEN w.assistant END
    ) proven
) v
WHERE w.id IS NOT NULL AND w.copies = 1 AND v.by_role IS NOT NULL
ORDER BY w.id;

COMMIT;
