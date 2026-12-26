-- #718: the chance from which each fleet caller acts on an answer, for the questions that had no row yet.
-- Without one a fitted model never decides. The values are the callers' own constants, and
-- crates/mike-fleet/src/launch/fleet/learned/cutoffs_tests.rs reads each caller just above and just below them.
--
-- 0 stands for an answer the caller takes at any chance: a wake, an escalation, nobody to blame.
-- A clause is shown from 0.7 and missing up to 0.3. Between the two it is neither, so both answers need 0.7.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('code_finding_keep', 'defers', '{"true": 0.5, "false": 0.5}'),
    ('code_finding_keep', 'specific', '{"true": 0.6, "false": 0.4}'),
    ('fleet_commit_message', 'diff_has_unmentioned_work', '{"true": 0.6, "false": 0.4}'),
    ('fleet_commit_message', 'message_describes_diff', '{"true": 0.4, "false": 0.6}'),
    ('fleet_stop_check', 'final_message_claims_done', '{"true": 0.6, "false": 0.4}'),
    ('fleet_wake_check', 'wake', '{"wake": 0, "*": 0.6}'),
    ('gate_blame', 'whose', '{"none": 0, "older": 0, "failed_before": 0, "machine": 0, "*": 0.5}'),
    ('leaf_judge', 'caveat_*', '{"true": 0.5, "false": 0.5}'),
    ('leaf_judge', 'clause_*_*', '{"true": 0.7, "false": 0.7}'),
    ('leaf_judge', 'runs_check_*', '{"true": 0.75, "false": 0.25}'),
    ('problem_solver', 'action', '{"escalate": 0, "needs_authority": 0, "*": 0.5}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
