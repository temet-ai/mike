SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.learning_sources
    ADD COLUMN IF NOT EXISTS measured_outcome_version integer CHECK (measured_outcome_version > 0);

COMMENT ON COLUMN decisions.learning_sources.measured_outcome_version IS
    'Extractor version reviewed as independent evidence for this exact item. NULL or a different version leaves the source out of automatic comparison. A measured outcome does not establish that this source represents the whole point.';

UPDATE decisions.learning_sources
   SET whole_point = false
 WHERE point = 'lesson_supply' AND source = 'lesson_receipt';

UPDATE decisions.learning_sources
   SET measured_outcome_version = version
 WHERE role = 'fit'
   AND (point, axis, source, writer, version) IN (
       ('turn_judge', 'check_happened', 'turn_outcomes_v1', 'code', 1),
       ('turn_judge', 'shipment_happened', 'turn_outcomes_v1', 'code', 1),
       ('turn_judge', 'delivery', 'turn_asked_act_v1', 'code', 1),
       ('session_judge', 'quality', 'operator_scored_session_v1', 'operator', 1),
       ('prod_detect', 'only_nudge', 'operator_meant_v1', 'operator', 1),
       ('fleet_triage', 'next_step', 'fleet_retry_verified_v1', 'code', 1),
       ('proposal_order', '*', 'typed_disposition', 'operator', 1),
       ('session_judge', 'outcome', 'session_went_on_alone_v1', 'session', 1),
       ('leaf_judge', 'criterion_*', 'leaf_named_check_after_v1', 'code', 2),
       ('leaf_judge', 'criterion_*', 'leaf_named_check_before_v1', 'code', 1),
       ('project_merge', 'same', 'remote_found_later', 'git', 1),
       ('blocked_dialog', 'which', 'later_signature', 'code', 1),
       ('probe_session', 'session_*', 'session_commit', 'git', 1),
       ('mail_reply_link', 'which', 'explicit_parent', 'session', 1),
       ('change_author', 'who', 'shell_text', 'session', 2),
       ('change_author', 'who', 'late_text', 'session', 1),
       ('lesson_supply', 'step_*', 'lesson_step_moment', 'session', 1),
       ('lesson_supply', 'step_*', 'lesson_step_kept_back', 'session', 1),
       ('lesson_supply', 'situation_*', 'lesson_situation_receipt', 'session', 1),
       ('lesson_supply', 'situation_*', 'lesson_situation_kept_back', 'session', 1),
       ('supply_verdict', 'situation_met', 'lesson_moment_came', 'session', 1),
       ('topic_assign', 'lesson_*', 'authored_topic', 'session', 1),
       ('topic_assign', 'lesson_*', 'tagged_topic', 'session', 1),
       ('lesson_audience', 'audience_*', 'authored_audience', 'session', 1),
       ('lesson_relation', 'relation', 'declared_replacement', 'session', 1),
       ('lesson_relate', 'relation_*', 'declared_replacement', 'session', 1)
   );
