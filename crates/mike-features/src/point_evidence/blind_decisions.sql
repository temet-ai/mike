WITH cases AS (
        SELECT n, md5('case ' || n)::uuid AS opportunity_id, md5('attempt ' || n)::uuid AS attempt_id,
               'request:' || n AS key
          FROM generate_series(1, 60) AS n
    ), asked AS (
        INSERT INTO decisions.records
            (id, point, mode, question_set, question_set_hash, model_requested, state, questions,
             request_body, outcome, answers)
        SELECT n, 'weasel_after', 'on', 'weasel_after_v1', 'h', 'm',
               jsonb_build_object('word', 'word ' || n),
               '{"used_as_weasel": {"type": "noul", "instructions": "?", "criteria": {}}}', '{}', 'ok', '{}'
          FROM cases
    ), opportunities AS (
        INSERT INTO decisions.opportunities
            (id, point, variant, subject_key, group_key, first_asked_at, known_until, eligibility, origin)
        SELECT opportunity_id, 'weasel_after', 'weasel_after_v1', key, key, now(), now(), 'eligible', 'live'
          FROM cases
    ), items AS (
        INSERT INTO decisions.items
            (id, opportunity_id, question_key, axis, item_key, position, target_type)
        OVERRIDING SYSTEM VALUE
        SELECT n, opportunity_id, 'used_as_weasel', 'used_as_weasel', key, 0, 'yes_no'
          FROM cases
    ), snapshots AS (
        INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
        SELECT opportunity_id, 'x',
               CASE WHEN n <= 50 THEN '{"used_as_weasel": {"negated": 1}}'::jsonb ELSE '{}'::jsonb END
          FROM cases
    ), attempts AS (
        INSERT INTO decisions.attempts
            (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at, record_id)
        SELECT attempt_id, opportunity_id, 'active', 'fresh', 'answered', 'm', 'm', now(), n
          FROM cases
    )
INSERT INTO decisions.attempt_answers
    (attempt_id, item_id, opportunity_id, method, decides, answer, probability)
SELECT attempt_id, n, opportunity_id, 'local_model', true, 'true', CASE WHEN n % 5 = 0 THEN 0.55 ELSE 0.97 END
  FROM cases
