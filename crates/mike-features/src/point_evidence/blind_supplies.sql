WITH cases AS (
        SELECT n, md5('supply ' || n)::uuid AS opportunity_id, md5('tried ' || n)::uuid AS attempt_id,
               'supplied_item:' || n AS key,
               CASE WHEN n = 30 THEN 'supply_verdict_program_v1' ELSE 'supply_verdict_v1' END AS variant,
               CASE WHEN n <= 20 OR n = 28 THEN 'situation_met' ELSE 'next_message_corrects_memory' END AS axis,
               CASE WHEN n <= 20 THEN NULL WHEN n = 27 THEN 'card_thread_call' ELSE 'lesson_receipt' END AS rule,
               CASE WHEN n = 30 THEN jsonb_build_object('program_next_message', 'round 2')
                    ELSE jsonb_build_object('operator_next_message', CASE WHEN n = 29 THEN ' ' ELSE 'no, not that' END) END
                   || jsonb_build_object('memory', 'lesson ' || n) AS state
          FROM generate_series(1, 32) AS n
    ), receipts AS (
        INSERT INTO decisions.lesson_receipts
            (supplied_item_id, revision, verdict, unsettled, available_at, writer, source, source_key, exposed_at)
        SELECT n, 1,
               CASE WHEN n = 31 THEN 'not_applicable' WHEN n = 32 THEN NULL
                    WHEN n % 2 = 0 THEN 'used' ELSE 'ignored' END,
               CASE WHEN n = 32 THEN 'no_capture' END,
               now(), 'code', (SELECT min(source) FROM decisions.lesson_receipt_sources), key, now()
          FROM cases
         WHERE rule = 'lesson_receipt'
    ), opportunities AS (
        INSERT INTO decisions.opportunities
            (id, point, variant, subject_key, group_key, first_asked_at, known_until, eligibility, reason, origin)
        SELECT opportunity_id, 'supply_verdict', variant, key, key, now(), now(),
               CASE WHEN rule IS NULL THEN 'eligible' ELSE 'settled_by_rule' END, rule, 'live'
          FROM cases
    ), items AS (
        INSERT INTO decisions.items
            (id, opportunity_id, question_key, axis, item_key, position, target_type)
        OVERRIDING SYSTEM VALUE
        SELECT n, opportunity_id, axis, axis, key, 0, 'yes_no'
          FROM cases
    ), snapshots AS (
        INSERT INTO decisions.snapshots (opportunity_id, state_hash, state, questions, features)
        SELECT opportunity_id, 'x', state,
               jsonb_build_object(axis, '{"type": "noul", "instructions": "?", "criteria": {}}'::jsonb),
               jsonb_build_object(axis, '{"next_words": 3}'::jsonb)
          FROM cases
    ), attempts AS (
        INSERT INTO decisions.attempts
            (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
        SELECT attempt_id, opportunity_id, 'active', CASE WHEN rule IS NULL THEN 'fresh' ELSE 'rule' END,
               'answered', 'm', 'm', now()
          FROM cases
    )
INSERT INTO decisions.attempt_answers
    (attempt_id, item_id, opportunity_id, method, decides, answer, probability)
SELECT attempt_id, n, opportunity_id, 'local_model', true, 'true', CASE WHEN n % 5 = 0 THEN 0.55 ELSE 0.97 END
  FROM cases
 WHERE rule IS NULL
