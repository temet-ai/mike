WITH cases AS (
        SELECT *, md5('o' || n)::uuid AS opportunity_id, md5('a' || n)::uuid AS attempt_id
          FROM (VALUES
                (1, 'session_judge', 'outcome', 'session_record', 'session_verdict:11', '"partial"'::jsonb),
                (2, 'session_judge', 'quality', 'session_record', 'session_verdict:12', '3'),
                (3, 'session_judge', 'outcome', 'session_record', 'session_verdict:13', '"unknown"'),
                (4, 'session_judge', 'outcome', 'session_record', 'session_verdict:14', '"success"'),
                (5, 'session_judge', 'outcome', 'session_record', 'session_verdict:16', '"partial"'),
                (6, 'session_judge', 'outcome', 'session_record', 'session_verdict:99', '"partial"'),
                (7, 'session_judge', 'outcome', 'session_record', 'session_verdict:17', '"partial"'),
                (8, 'weasel_after', 'used_as_weasel', 'cut_review', 'cut:801', 'true'),
                (9, 'weasel_after', 'used_as_weasel', 'cut_review', 'cut:802', 'true')
               ) AS c(n, point, question, consumer, destination, effective)
    ), opportunities AS (
        INSERT INTO decisions.opportunities
            (id, point, variant, subject_key, group_key, session_id, first_asked_at, known_until,
             eligibility, origin)
        SELECT opportunity_id, point, 'v', 's' || n, 's' || n, n, now() - interval '2 hours',
               now() - interval '2 hours', 'eligible', 'live'
          FROM cases
    ), items AS (
        INSERT INTO decisions.items
            (id, opportunity_id, question_key, axis, item_key, position, target_type)
        OVERRIDING SYSTEM VALUE
        SELECT n, opportunity_id, question, question, 's' || n, 0, 'choice' FROM cases
    ), attempts AS (
        INSERT INTO decisions.attempts
            (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
        SELECT attempt_id, opportunity_id, 'active', 'fresh', 'answered', 'm', 'm',
               now() - interval '2 hours'
          FROM cases
    ), effects AS (
        INSERT INTO decisions.effects
            (id, attempt_id, item_id, opportunity_id, consumer, action, effective, destination,
             status, decided_at)
        OVERRIDING SYSTEM VALUE
        SELECT n, attempt_id, n, opportunity_id, consumer, 'store', effective, destination,
               'intended', now() - interval '1 hour'
          FROM cases
    ), verdicts AS (
        INSERT INTO session_judges.verdicts
            (id, session_id, outcome_id, quality_score, judge_model, rubric_version, judged_at,
             created_at, mode, bundle_id, slices, failure_tags)
        OVERRIDING SYSTEM VALUE
        SELECT v.id, v.session_id, o.id, v.quality, 'm', 3, now(), now() - interval '90 minutes',
               v.mode, 1, '{}', '{}'
          FROM (VALUES (11, 1, 'partial', 0.5, 'live'), (12, 2, 'partial', 0.7, 'live'),
                       (13, 3, 'unknown', NULL, 'live'), (14, 4, 'partial', 0.5, 'live'),
                       (15, 5, 'partial', 0.5, 'live'), (16, 6, 'partial', 0.5, 'live'),
                       (17, 7, 'partial', 0.5, 'eval')
               ) AS v(id, session_id, outcome, quality, mode)
          JOIN session_judges.outcomes o ON o.code = v.outcome
    )
INSERT INTO requests.response_cuts
    (request_id, word, word_start, sentence, cut_at, judged_weasel, judged_probability, judged_at)
VALUES (801, 'just', 0, 'just', now() - interval '3 hours', true, 0.9, now() - interval '50 minutes'),
       (802, 'just', 0, 'just', now() - interval '3 hours', false, 0.1, now() - interval '50 minutes')
