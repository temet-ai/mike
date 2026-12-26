-- #718: from which chance each caller acts on an answer. A fitted model may answer only above it, with
-- its own measured chance; below it today's model is asked. The values are the callers' own constants.
-- crates/mike/src/decision_cutoffs_tests.rs runs each caller's own reading just above and just below
-- them, so a constant that changes without its row fails there.
--
-- A yes that counts from p on needs p for true and 1 - p for false.
--
-- These questions have no row on purpose, so no fitted model answers them. Their callers compare the
-- chances of several answers, and one of them could come from a fitted model while another comes from the
-- language model, which would turn the order round:
--   proposal_order, topic_merge     the items of one list are ranked by their chance
--   thread_status finished, parked  the higher of the two decides which status is suggested
--   project_merge same              the suggestions are listed by their chance
-- A question without a caller's reading in replay has none either: nothing shows what its caller makes of
-- an answer.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('change_author', 'who', '{"unknown": 0, "*": 0.5}'),
    ('diagnostic_phrase', 'match_*', '{"true": 0.5, "false": 0.5}'),
    ('directive', 'unit_*', '{"*": 0.6}'),
    ('fleet_effort', 'step_*', '{"*": 0.6}'),
    ('fleet_stop_check', 'question_to_coordinator_unanswered', '{"true": 0.6, "false": 0.4}'),
    ('fleet_stop_check', 'waiting_on_something_running', '{"true": 0.6, "false": 0.4}'),
    ('fleet_triage', 'next_step', '{"*": 0}'),
    ('label_prelabel', 'turn_*', '{"*": 0}'),
    ('leaf_judge', 'criterion_*', '{"true": 0.75, "false": 0.75}'),
    ('lesson_relation', 'relation', '{"unrelated": 0, "*": 0.5}'),
    ('mail_reply_link', 'which', '{"*": 0}'),
    ('needs_operator', 'needs_operator', '{"true": 0.3, "false": 0.7}'),
    ('probe_session', 'session_*', '{"true": 0.5, "false": 0.5}'),
    ('prod_detect', 'only_nudge', '{"true": 0.5, "false": 0.5}'),
    ('repeats_group', 'pair_*', '{"true": 0.8, "false": 0.2}'),
    ('search_grade', 'used_result', '{"*": 0}'),
    ('skill_trigger', 'message_*', '{"none": 0, "*": 0.5}'),
    ('supply_verdict', 'acted_on_memory', '{"true": 0.7, "false": 0.7}'),
    ('supply_verdict', 'situation_met', '{"true": 0.5, "false": 0.5}'),
    ('thread_pick', 'about_a_candidate_thread', '{"true": 0.7, "false": 0.3}'),
    ('thread_pick', 'thread', '{"none": 0, "*": 0.5}'),
    ('topic_assign', 'lesson_*', '{"new": 0, "*": 0.5}'),
    ('turn_judge', 'check_happened', '{"true": 0.7, "false": 0.3}'),
    ('turn_judge', 'shipment_happened', '{"true": 0.7, "false": 0.3}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
