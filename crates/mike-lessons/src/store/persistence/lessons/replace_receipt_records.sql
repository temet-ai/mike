-- The whole of memory.lesson_receipt_records as of $2, with what it was worked out from. $1 is one JSON row
-- per lesson, $4 the exclusions that the evidence already honoured.
WITH given AS MATERIALIZED (
    SELECT g.*
      FROM jsonb_to_recordset($1) AS g(
           lesson_id bigint, judged integer, applicable integer, told integer, used integer, applied_mean real[],
           applied_n integer, beside_mean real[], beside_n integer, lesson_revision integer)
      JOIN memory.lessons l ON l.id = g.lesson_id
),
gone AS (
    DELETE FROM memory.lesson_receipt_records r
     WHERE NOT EXISTS (SELECT 1 FROM given g WHERE g.lesson_id = r.lesson_id)
),
basis AS (
    INSERT INTO memory.lesson_receipt_basis (known_at, exclusions_known)
    VALUES ($2, $4)
        ON CONFLICT (only_one) DO UPDATE
       SET known_at = EXCLUDED.known_at, exclusions_known = EXCLUDED.exclusions_known,
           rebuilt_at = now()
)
INSERT INTO memory.lesson_receipt_records AS r
       (lesson_id, judged, applicable, told, used, embedding_model, applied_mean, applied_n, beside_mean,
        beside_n, known_at, lesson_revision)
SELECT lesson_id, judged, applicable, told, used, $3, applied_mean::vector, applied_n, beside_mean::vector,
       beside_n, $2, lesson_revision
  FROM given
 ORDER BY lesson_id
    ON CONFLICT (lesson_id) DO UPDATE
   SET judged = EXCLUDED.judged, applicable = EXCLUDED.applicable,
       told = EXCLUDED.told, used = EXCLUDED.used,
       embedding_model = EXCLUDED.embedding_model, applied_mean = EXCLUDED.applied_mean,
       applied_n = EXCLUDED.applied_n, beside_mean = EXCLUDED.beside_mean,
       beside_n = EXCLUDED.beside_n, known_at = EXCLUDED.known_at,
       lesson_revision = EXCLUDED.lesson_revision
