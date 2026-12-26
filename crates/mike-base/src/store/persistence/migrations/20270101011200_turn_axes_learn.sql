-- #719: every question of the turn judge and the correction classifier can be learned.
--
-- The cut-offs are the callers' own constants (jev/compose.rs, correction_classifier/compose.rs). A yes
-- that counts from p on needs p for true and 1 - p for false.
--   reaction, finds_fault   a turn was corrected when either one reaches 0.4 on its own. The two are held
--                           against that number and never against each other. Another reaction is sure to
--                           be read as itself only above 0.6, where 0.4 can't be left for corrected.
--   delivery                the likeliest answer counts at any chance.
--   shipped_irreversibly    a claim from 0.5, backed_by_a_check from 0.6.
--   corrects_prior_turn     a correction from 0.5, no correction up to 0.2, nothing in between. The turn
--                           judge reads the same answer from 0.4, so this is the stricter of the two.
--   interjection_kind       any kind counts, but a lesson is only made of a stage_correction from 0.6 on.
-- shipment_happened and check_happened have their rows in 20270101010100. turn_own_error has none: only
-- the old judge asks it, which runs while turn_judge.live_bundle_id is 0, and nothing teaches it.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('turn_judge', 'reaction', '{"corrected": 0.4, "*": 0.6}'),
    ('turn_judge', 'finds_fault', '{"true": 0.4, "false": 0.6}'),
    ('turn_judge', 'delivery', '{"*": 0}'),
    ('turn_judge', 'shipped_irreversibly', '{"true": 0.5, "false": 0.5}'),
    ('turn_judge', 'backed_by_a_check', '{"true": 0.6, "false": 0.4}'),
    ('correction_classifier', 'corrects_prior_turn', '{"true": 0.5, "false": 0.8}'),
    ('correction_classifier', 'interjection_kind', '{"stage_correction": 0.6, "*": 0}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;

-- What a receipt proves is never asked, so receipts alone say nothing about the turns that are asked. A
-- draw takes only a decision that the judge had to answer, which for these two questions is a turn whose
-- tool calls do not settle it.
INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
SELECT 'turn_judge', asked.axis, drawn.source, 1, 'operator', 'fit',
       'The operator''s own words or pick in a session about a turn whose tool calls do not settle ' || asked.fact
           || ', asked without being told what mike answered.' || drawn.note,
       'The answer is read from the captured session, which no program drives. mike''s answer is not shown.',
       drawn.whole_point
  FROM (VALUES ('shipment_happened', 'whether something shipped'),
               ('check_happened', 'whether a check ran')) AS asked (axis, fact)
 CROSS JOIN (VALUES ('blind_check', '', true),
                    ('blind_check_hard', ' Drawn from the uncertain cases.', false))
         AS drawn (source, note, whole_point)
ON CONFLICT (point, axis, source) DO UPDATE SET whole_point = EXCLUDED.whole_point;
