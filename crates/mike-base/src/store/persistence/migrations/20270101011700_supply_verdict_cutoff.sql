-- #718: from which chance the supply verdict acts on its question about the next message, as
-- 20270101010100 has it for the other two. The verdict reads a yes from 0.7 on and a no up to 0.3
-- (YES_AT and NO_AT in judge_worker/supply_verdict/jev.rs); between them it gives no verdict.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('supply_verdict', 'next_message_corrects_memory', '{"true": 0.7, "false": 0.7}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
