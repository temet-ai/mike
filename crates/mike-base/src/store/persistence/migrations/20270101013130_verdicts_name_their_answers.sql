-- #719: a verdict said "shipped" when the text claimed a shipment and a model found it likely. And whether
-- the four answers about shipping and checking had reached the verdict could not be checked, because the
-- row did not hold them: any verdict stored at about the same time counted as the proof.
--
-- A delivery is now shipped only when the turn's own calls prove it. The row keeps the three things apart
-- and names the decisions it was made from.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_verdicts
    ADD COLUMN facts    jsonb,
    ADD COLUMN attempts uuid[] NOT NULL DEFAULT '{}';

COMMENT ON COLUMN memory.turn_verdicts.facts IS
'What the judge took for true, apart from what was only said: {"delivery", "shipment": {"happened", "likely", "claimed"}, "check": {the same}}. happened: what the turn''s own calls prove, null when they cannot tell. likely: a model''s estimate, asked only then, and never a proof. claimed: whether the final answer says so. NULL for a verdict from before this column or from a judge that was not asked.';
COMMENT ON COLUMN memory.turn_verdicts.attempts IS
'The decisions this verdict was made from (decisions.attempts.id). An answer has reached the verdict only when its attempt is named here and the row holds the same. Empty for a verdict from before this column.';
