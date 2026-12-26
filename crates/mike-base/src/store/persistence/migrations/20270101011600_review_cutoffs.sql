-- Three questions that only a blind check gives answers for. Without a row here no fitted model may answer them.
-- quality: the caller takes the mean of the levels and not the likeliest one. Above these chances the mean is
-- nearest to that level wherever the rest of the chance lies, so the level that was tested is the one that is used.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('session_judge', 'outcome', '{"in_progress": 0, "unknown": 0, "*": 0.5}'),
    ('session_judge', 'quality', '{"0": 0.875, "1": 0.834, "2": 0.75, "3": 0.834, "4": 0.875}'),
    ('weasel_after', 'used_as_weasel', '{"true": 0.5, "false": 0.5}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
