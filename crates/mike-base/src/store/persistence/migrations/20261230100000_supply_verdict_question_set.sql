-- #678: each Jev supply verdict records the question set that wrote it, so the supply-verdict
-- pass can judge verdicts written under an older set again. Model verdicts keep NULL.
-- Jev verdicts written before this column existed are marked with the set in force when they
-- were judged: supply_verdict_v4 from #753's merge (2026-12-10 20:16 UTC), supply_verdict_v3
-- before it.

ALTER TABLE memory.supplied_item_verdicts ADD COLUMN IF NOT EXISTS question_set text;

UPDATE memory.supplied_item_verdicts
   SET question_set = CASE
           WHEN judged_at >= timestamptz '2026-12-10 20:16:20+00' THEN 'supply_verdict_v4'
           ELSE 'supply_verdict_v3'
       END
 WHERE rationale LIKE 'Jev:%'
   AND question_set IS NULL;

COMMENT ON COLUMN memory.supplied_item_verdicts.question_set IS
    'The Jev question set that wrote this verdict; NULL when the model judge wrote it.';
