-- #718: two questions of the retrieval points had no cut-off, so no fitted model could answer them. The
-- values are the callers' own: semantic::tag_decide::MIN_PATTERN and
-- rerank_nightly::search_decide::MIN_RELEVANT. Each answer is acted on by itself there, never compared
-- with the chance of another.
--
-- A policy row for a question replaces the row for the whole point. The row that 20270101010100 added for
-- repeats_group pair_* therefore hid what 20270101005000 says of repeats_group: that two different asks
-- may not be joined more often than today, and that joining them costs twice as much.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('search_grade', 'result_*', '{"true": 0.5, "false": 0.5}'),
    ('semantic_tag', 'correction_*', '{"none": 0, "*": 0.5}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;

UPDATE decisions.learning_policies one
   SET protected = whole.protected, error_costs = whole.error_costs
  FROM decisions.learning_policies whole
 WHERE one.point = 'repeats_group' AND one.axis = 'pair_*'
   AND whole.point = one.point AND whole.axis = '*'
   AND one.protected IS NULL AND one.error_costs = '{}';
