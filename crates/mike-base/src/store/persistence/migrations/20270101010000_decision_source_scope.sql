-- An observation can settle one case without being a fair sample of the
-- cases a fitted model would see. Keep those examples and their separate
-- score. A win on that subset cannot switch on a model for all cases.
UPDATE decisions.learning_sources
   SET whole_point = false
 WHERE (point, source) IN (
    ('fleet_triage', 'fleet_check_rerun_v1'),
    ('leaf_judge', 'leaf_named_check_after_v1'),
    ('gate_blame', 'gate_first_bad_revision_v1'),
    ('change_author', 'shell_text'),
    ('mail_reply_link', 'explicit_parent'),
    ('mail_reply_link', 'reply_action'),
    ('thread_status', 'work_continued'),
    ('probe_session', 'session_commit'),
    ('probe_session', 'third_operator_prompt'),
    ('diagnostic_phrase', 'operator_called_excuse'),
    ('directive', 'operator_restated'),
    ('lesson_relation', 'declared_replacement'),
    ('topic_assign', 'authored_topic'),
    ('recall_topic', 'recall_retry'),
    ('repeats_group', 'ask_added'),
    ('search_grade', 'search_result_used'),
    ('skill_trigger', 'skill_named'),
    ('skill_trigger', 'skill_applied'),
    ('thread_pick', 'thread_named'),
    ('thread_pick', 'thread_opened'),
    ('thread_pick', 'thread_opened_not_offered'),
    ('thread_pick', 'thread_started'),
    ('supply_verdict', 'lesson_applied'),
    ('turn_judge', 'turn_receipts_v1')
 );

-- Pairs without a reliable call site have to be reviewed independently.
INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
VALUES ('log_group', 'same', 'blind_check', 1, 'operator', 'fit',
        'An operator compared two statements without seeing the grouping.',
        'Only the answer to a uniformly drawn unresolved pair counts for promotion.', true)
ON CONFLICT DO NOTHING;

-- Only uniform draws count in the comparison on the deployed population.
-- Copy each allowed axis separately. A hard case can never enable a new
-- axis, override a test reservation or give a reviewer more authority.
INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
SELECT point, axis, 'blind_check_hard', version, writer, role, observes,
       'Drawn from uncertain cases. ' || reason, false
  FROM decisions.learning_sources
 WHERE source = 'blind_check'
ON CONFLICT (point, axis, source) DO UPDATE
   SET whole_point = false;

ALTER TABLE decisions.learning_sources ALTER COLUMN whole_point SET DEFAULT false;
