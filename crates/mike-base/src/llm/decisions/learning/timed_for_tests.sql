WITH due AS (
    SELECT gen_random_uuid() AS id, gen_random_uuid() AS attempt,
           'timing:' || n AS item_key, n
      FROM generate_series(1, 30) n
), opportunities AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    SELECT id, $1, $2, item_key, item_key, 'eligible', now(), now() FROM due
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, q.key, q.key, item_key, q.position - 1, 'yes_no'
      FROM due CROSS JOIN jsonb_object_keys($4) WITH ORDINALITY AS q(key, position)
    RETURNING id, opportunity_id
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
    SELECT id, item_key, jsonb_build_object($3::text,
           jsonb_build_object('signal', 0.99, 'noise', n / 30.0, 'always', 1.0))
      FROM due
), records AS (
    INSERT INTO decisions.records (point, mode, question_set, question_set_hash, model_requested,
                                   state, questions, answers, request_body, outcome, usage, source_ref)
    SELECT $1, 'on', $2, 'fixture', 'local/test', '{}', $4,
           jsonb_build_object($3::text, '{"type":"noul","noul":0.2}'::jsonb,
                              'other', '{"type":"noul","noul":0.8}'::jsonb),
           '{}', 'ok',
           jsonb_build_object('fit_timing', $5::jsonb), id::text
      FROM due
    RETURNING id, source_ref
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, record_id, role, origin, outcome, answerer, answerer_revision,
            asked_at, took_ms, deadline_ms, machine_uuid)
    SELECT d.attempt, d.id, r.id, 'active', 'fresh', 'answered', 'local/test', $6,
           now() - interval '250 ms', 200, 600, $7
      FROM due d JOIN records r ON r.source_ref = d.id::text
)
INSERT INTO decisions.effects
       (attempt_id, item_id, opportunity_id, consumer, action, status, decided_at)
SELECT due.attempt, items.id, due.id, 'caller', 'none', 'no_action', now()
  FROM due JOIN items ON items.opportunity_id = due.id
