-- The same receipt again only moves checked_at. Another one is the next revision, available from now. The first
-- receipt of a window that had closed before its source was installed is available from that close plus the 30
-- minutes the sweep waits, as in write.sql.
WITH given AS (
    SELECT * FROM jsonb_to_recordset($1::jsonb) AS g(
        item_id bigint, lesson_id bigint, lesson_revision integer, session_id bigint, request_id bigint,
        applicable boolean, both_ways boolean, unsettled text, source text, source_key text, evidence jsonb,
        closed_at timestamptz)
),
compared AS (
    SELECT g.*, coalesce(held.revision, 0) + 1 AS revision,
           CASE WHEN held.item_id IS NULL AND g.closed_at + interval '30 minutes' < s.installed_at
                THEN g.closed_at + interval '30 minutes' ELSE $2::timestamptz END AS available_at,
           held.item_id IS NOT NULL
           AND (held.applicable, held.both_ways, held.unsettled, held.source, held.source_key, held.evidence)
               IS NOT DISTINCT FROM
               (g.applicable, g.both_ways, g.unsettled, g.source, g.source_key, g.evidence) AS same
      FROM given g
      JOIN decisions.lesson_receipt_sources s ON s.source = g.source
      LEFT JOIN decisions.lesson_candidate_receipts held ON held.item_id = g.item_id
),
checked AS (
    UPDATE decisions.lesson_candidate_receipts held SET checked_at = $2::timestamptz
      FROM compared c
     WHERE c.same AND held.item_id = c.item_id
)
INSERT INTO decisions.lesson_candidate_receipts
       (item_id, revision, lesson_id, lesson_revision, session_id, request_id, applicable, both_ways,
        unsettled, source, source_key, evidence, available_at, recorded_at, checked_at)
SELECT c.item_id, c.revision, c.lesson_id, c.lesson_revision, c.session_id, c.request_id, c.applicable,
       c.both_ways, c.unsettled, c.source, c.source_key, c.evidence, c.available_at, $2::timestamptz,
       $2::timestamptz
  FROM compared c
 WHERE NOT c.same
    ON CONFLICT (item_id) DO UPDATE
   SET revision = EXCLUDED.revision, applicable = EXCLUDED.applicable, both_ways = EXCLUDED.both_ways,
       unsettled = EXCLUDED.unsettled, source = EXCLUDED.source, source_key = EXCLUDED.source_key,
       evidence = EXCLUDED.evidence, available_at = EXCLUDED.available_at,
       recorded_at = EXCLUDED.recorded_at, checked_at = EXCLUDED.checked_at
