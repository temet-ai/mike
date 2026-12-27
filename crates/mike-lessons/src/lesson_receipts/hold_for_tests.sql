-- One lesson that a live decision kept back, with everything that makes it sure. $1: the request the decision was
-- for, $2: the lesson's text, $3: what is different from a sure hold. past: the decision was filled in from its
-- record, which has the words of the prompt and of the lesson.
WITH told AS (
    SELECT coalesce(t.asks, 'lesson') AS asks, coalesce(t.action, 'held') AS action,
           coalesce(t.outcome, 'answered') AS outcome, coalesce(t.revision, '1') AS revision,
           coalesce(t.linked, true) AS linked, coalesce(t.effect, true) AS has_effect,
           coalesce(t.second_attempt, false) AS second_attempt, coalesce(t.numbers, true) AS numbers,
           coalesce(t.past, false) AS past,
           t.left_out_by, t.failure, t.overridden_by, gen_random_uuid() AS decision,
           gen_random_uuid() AS attempt
      FROM jsonb_to_record($3::jsonb) AS t(
           asks text, action text, outcome text, revision text, linked boolean, effect boolean,
           second_attempt boolean, numbers boolean, past boolean, left_out_by text, failure text, overridden_by text)
), asked_for AS (
    SELECT r.id, r.session_id, r.created_at FROM requests.requests r WHERE r.id = $1
), lesson AS (
    INSERT INTO memory.lessons (project_id, kind_id, text)
    SELECT r.project_id, k.id, $2::text
      FROM requests.requests r CROSS JOIN memory.lesson_kinds k
     WHERE r.id = $1 AND k.code = 'correction'
    RETURNING id
), opportunity AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, session_id, first_asked_at, known_until, eligibility,
            origin)
    SELECT t.decision, 'lesson_supply',
           CASE t.asks WHEN 'step' THEN 'lesson_step_v1' ELSE 'lesson_supply_v5' END,
           'asked:' || t.decision, 'session:' || q.session_id, q.session_id, q.created_at, q.created_at,
           'eligible', CASE WHEN t.past THEN 'backfill' ELSE 'live' END
      FROM told t CROSS JOIN asked_for q
), items AS (
    INSERT INTO decisions.items
           (opportunity_id, question_key, axis, item_key, item_revision, position, target_type, left_out_by)
    SELECT t.decision, p.prefix || l.id, p.prefix || '*', 'asked:' || t.decision || '/' || p.prefix || l.id,
           CASE WHEN p.prefix <> 'situation_' THEN nullif(t.revision, '') END, 0, 'yes_no', t.left_out_by
      FROM told t CROSS JOIN lesson l
      JOIN (VALUES ('lesson_'), ('situation_'), ('step_')) p(prefix)
        ON (p.prefix = 'step_') = (t.asks = 'step')
    RETURNING id, question_key
), snapshot AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
    SELECT t.decision, 'h',
           CASE WHEN t.numbers THEN jsonb_build_object(t.asks || '_' || l.id, jsonb_build_object(
               'prompt_match', 0.5, 'no_prompt_match', 0, 'recent_match', 0.5, 'no_recent_match', 0,
               'situation', 0, 'no_situation', 1, 'names_match', 0, 'words_match', 0, 'judged', 0,
               'applicable', 0, 'told', 0, 'used', 0, 'correction', 1, 'preference', 0, 'warning', 0,
               'situational', 1, 'program', 0, 'chars', 40)) ELSE '{}' END
      FROM told t CROSS JOIN lesson l
), record AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions, request_body,
            outcome, answers, session_id)
    SELECT 'lesson_supply', 'on', 'lesson_supply_v5', 'h', 'local/small',
           CASE WHEN t.past
                THEN jsonb_build_object('task', 'ship the tide table', 'lessons', jsonb_build_object(
                         l.id::text, jsonb_build_object('kind', 'correction', 'text', left($2::text, 700))))
                ELSE '{"task": "ship the tide table"}' END,
           jsonb_build_object(t.asks || '_' || l.id, jsonb_build_object('type', 'noul')), '{}', 'ok',
           jsonb_build_object(t.asks || '_' || l.id, jsonb_build_object('type', 'noul', 'noul', 0.2)),
           q.session_id
      FROM told t CROSS JOIN lesson l CROSS JOIN asked_for q
    RETURNING id
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at, record_id)
    SELECT t.attempt, t.decision, 'active', 'fresh', t.outcome, 'm', 'm', q.created_at, r.id
      FROM told t CROSS JOIN asked_for q CROSS JOIN record r
     UNION ALL
    SELECT gen_random_uuid(), t.decision, 'active', 'reused', 'answered', 'm', 'm', q.created_at, NULL
      FROM told t CROSS JOIN asked_for q
     WHERE t.second_attempt
), linked AS (
    INSERT INTO decisions.attempt_requests (attempt_id, request_id, how)
    SELECT t.attempt, q.id, 'prompt' FROM told t CROSS JOIN asked_for q WHERE t.linked
), effect AS (
    INSERT INTO decisions.effects
           (attempt_id, item_id, opportunity_id, consumer, action, overridden_by, failure, decided_at)
    SELECT t.attempt, i.id, t.decision, 'lesson_supply', t.action, t.overridden_by, t.failure, q.created_at
      FROM told t CROSS JOIN asked_for q
      JOIN items i ON i.question_key LIKE t.asks || '\_%'
     WHERE t.has_effect
)
SELECT i.id AS item_id, l.id AS lesson_id
  FROM told t CROSS JOIN lesson l
  JOIN items i ON i.question_key = t.asks || '_' || l.id
