-- A receipt that says something new is the item's next revision and is available from now. The first
-- receipt of an item whose window had closed before its source was installed is available from that
-- close plus the 30 minutes the sweep waits. So is a receipt of a newer source over one from before that source
-- was installed, as long as it takes nothing back: what it reads had happened by then. One that says otherwise is
-- a correction and is available from now. A receipt that says the same is only marked as checked.
-- The sweep and the supply verdict may check the same item concurrently. Recheck the revision
-- and the check time under the row lock. A later check can advance the time without a revision.
-- Take revisions in item order and skip busy rows that only need a check time.
WITH given AS (
    SELECT * FROM jsonb_to_recordset($1::jsonb) AS g(
        supplied_item_id bigint, verdict text, unsettled text, closed_at timestamptz, source text,
        source_key text, exposed_at timestamptz, applicable boolean, both_ways boolean, followed boolean,
        before_supply boolean, accessed boolean, action_failed boolean, evidence jsonb)
),
compared AS (
    SELECT g.*, coalesce(held.revision, 0) + 1 AS revision,
           CASE WHEN g.closed_at + interval '30 minutes' < s.installed_at
                 AND (held.supplied_item_id IS NULL
                      OR (held.recorded_at < s.installed_at
                          AND (held.verdict IS NULL OR held.verdict = g.verdict)
                          AND (held.applicable IS NULL OR held.applicable = g.applicable)))
                THEN greatest(g.closed_at + interval '30 minutes', held.available_at)
                ELSE $2::timestamptz END AS available_at,
           held.supplied_item_id IS NOT NULL
           AND (held.verdict, held.unsettled, held.source, held.source_key, held.exposed_at,
                held.applicable, held.both_ways, held.followed, held.before_supply, held.accessed,
                held.action_failed, held.evidence)
               IS NOT DISTINCT FROM
               (g.verdict, g.unsettled, g.source, g.source_key, g.exposed_at,
                g.applicable, g.both_ways, g.followed, g.before_supply, g.accessed,
                g.action_failed, g.evidence) AS same
      FROM given g
      JOIN decisions.lesson_receipt_sources s ON s.source = g.source
      LEFT JOIN decisions.lesson_receipts held ON held.supplied_item_id = g.supplied_item_id
     WHERE held.supplied_item_id IS NULL OR held.checked_at <= $2::timestamptz
),
unchanged AS (
    SELECT held.supplied_item_id
      FROM compared c
      JOIN decisions.lesson_receipts held
        ON held.supplied_item_id = c.supplied_item_id AND held.revision = c.revision - 1
     WHERE c.same AND held.checked_at < $2::timestamptz
       FOR NO KEY UPDATE OF held SKIP LOCKED
),
checked AS (
    UPDATE decisions.lesson_receipts held SET checked_at = $2::timestamptz
      FROM unchanged u
     WHERE held.supplied_item_id = u.supplied_item_id
)
INSERT INTO decisions.lesson_receipts AS held
       (supplied_item_id, revision, verdict, unsettled, available_at, recorded_at, writer, source,
        source_key, exposed_at, applicable, both_ways, followed, before_supply, accessed, action_failed,
        evidence, checked_at)
SELECT c.supplied_item_id, c.revision, c.verdict, c.unsettled, c.available_at, $2::timestamptz,
       'session', c.source, c.source_key, c.exposed_at, c.applicable, c.both_ways, c.followed, c.before_supply,
       c.accessed, c.action_failed, c.evidence, $2::timestamptz
  FROM compared c
 WHERE NOT c.same
 ORDER BY c.supplied_item_id
    ON CONFLICT (supplied_item_id) DO UPDATE
   SET revision = EXCLUDED.revision, verdict = EXCLUDED.verdict, unsettled = EXCLUDED.unsettled,
       available_at = EXCLUDED.available_at, recorded_at = EXCLUDED.recorded_at,
       writer = EXCLUDED.writer, source = EXCLUDED.source, source_key = EXCLUDED.source_key,
       exposed_at = EXCLUDED.exposed_at, applicable = EXCLUDED.applicable, both_ways = EXCLUDED.both_ways,
       followed = EXCLUDED.followed, before_supply = EXCLUDED.before_supply,
       accessed = EXCLUDED.accessed, action_failed = EXCLUDED.action_failed,
       evidence = EXCLUDED.evidence, checked_at = EXCLUDED.checked_at
 WHERE held.revision = EXCLUDED.revision - 1 AND held.checked_at <= EXCLUDED.checked_at
RETURNING held.verdict
