-- One lesson that went out after a tool step, with everything that ties the two together. $1: the
-- admitted session, $2: the project, $3: what is different from a whole and matched delivery.
WITH told AS (
    SELECT coalesce(t.applied, true) AS applied, coalesce(t.done_in, 'carrier') AS done_in,
           coalesce(t.step_between, false) AS step_between,
           coalesce(t.other_attempt, false) AS other_attempt,
           coalesce(t.status, 'delivered') AS status, coalesce(t.asked_revision, '1') AS asked_revision,
           coalesce(t.question_set, 'lesson_step_v1') AS question_set,
           coalesce(t.given_at, 'step') AS given_at, coalesce(t.both_ways, true) AS both_ways,
           coalesce(t.decision_known, true) AS decision_known,
           t.by_hand, gen_random_uuid() AS decision, gen_random_uuid() AS attempt
      FROM jsonb_to_record($3::jsonb) AS t(
           applied boolean, done_in text, step_between boolean, other_attempt boolean, status text,
           asked_revision text, question_set text, given_at text, both_ways boolean,
           decision_known boolean, by_hand text)
), the_session AS (
    SELECT $1::bigint AS id
), lesson AS (
    INSERT INTO memory.lessons (project_id, kind_id, text)
    SELECT $2, k.id, 'Before pushing, run `scripts/lint`.'
      FROM memory.lesson_kinds k WHERE k.code = 'correction'
    RETURNING id
), numbered AS MATERIALIZED (
    SELECT nth, nextval(pg_get_serial_sequence('requests.requests', 'id')) AS id FROM generate_series(1, 4) nth
), turn AS (
    INSERT INTO memory.operator_turns (session_id, project_id, start_request_id, end_request_id, created_at)
    SELECT s.id, $2, n.id, n.id, now() - interval '2 minutes'
      FROM the_session s JOIN numbered n ON n.nth = 1
    RETURNING id
), sent AS (
    INSERT INTO requests.requests
           (id, operator_turn_id, session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
            status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
            created_at, completed_at)
    OVERRIDING SYSTEM VALUE
    SELECT n.id, t.id, s.id, $2, m.id, '/v1/messages', false, 0, true, st.id, '{}'::jsonb, '', '', tt.id, o.id,
           now() - ago.at, now() - ago.at
      FROM the_session s
     CROSS JOIN turn t
     CROSS JOIN told
     CROSS JOIN requests.methods m
     CROSS JOIN requests.statuses st
     CROSS JOIN requests.turn_types tt
     CROSS JOIN requests.turn_origins o
     CROSS JOIN (VALUES (1, interval '60 seconds'), (2, interval '45 seconds'),
                        (3, interval '40 seconds'), (4, interval '20 seconds')) AS ago(nth, at)
      JOIN numbered n ON n.nth = ago.nth
     WHERE m.code = 'POST' AND st.code = 'complete' AND tt.code = 'user_prompt' AND o.code = 'primary'
       AND (told.step_between OR ago.at <> interval '45 seconds')
    RETURNING id, created_at
), requests AS (
    SELECT id, CASE now() - created_at WHEN interval '60 seconds' THEN 'step'
                                       WHEN interval '45 seconds' THEN 'between'
                                       WHEN interval '40 seconds' THEN 'carrier'
                                       ELSE 'later' END AS part
      FROM sent
), opportunity AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, session_id, first_asked_at, known_until,
            eligibility)
    SELECT told.decision, 'lesson_supply', told.question_set, 'step:' || told.decision,
           'session:' || s.id, s.id, now() - interval '50 seconds', now() - interval '50 seconds',
           'eligible'
      FROM told CROSS JOIN the_session s
), item AS (
    INSERT INTO decisions.items
           (opportunity_id, question_key, axis, item_key, item_revision, position, target_type)
    SELECT told.decision, 'step_' || l.id, 'step_*', 'step:' || told.decision || '/lesson:' || l.id,
           told.asked_revision, 0, 'yes_no'
      FROM told CROSS JOIN lesson l
    RETURNING id
), snapshot AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
    SELECT told.decision, 'h',
           jsonb_build_object('step_' || l.id, jsonb_build_object('did_commit', 1, 'step_match', 0.5))
      FROM told CROSS JOIN lesson l
), record AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions,
            request_body, outcome, session_id)
    SELECT 'lesson_supply', 'on', told.question_set, 'h', 'm', '{"task": "ship the tide table"}',
           jsonb_build_object('step_' || l.id, jsonb_build_object('type', 'noul')), '{}', 'ok', s.id
      FROM told CROSS JOIN the_session s CROSS JOIN lesson l
    RETURNING id
), attempt AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at, record_id)
    SELECT told.attempt, told.decision, 'active', 'fresh', 'answered', 'm', 'm',
           now() - interval '50 seconds', r.id
      FROM told CROSS JOIN record r
), supply AS (
    INSERT INTO memory.supplied_items
           (session_id, request_id, item_kind, lesson_id, route, score, chance, item_text, supplied_at,
            chosen_by, decision_attempt, lesson_revision, given_at, decision_known)
    SELECT s.id, r.id, 'lesson', l.id, 'mod', 0.5, 1,
           E'Before pushing,\n  run `scripts/lint`.', now() - interval '40 seconds', 'step',
           CASE WHEN told.other_attempt THEN gen_random_uuid() ELSE told.attempt END, 1, told.given_at,
           told.decision_known
      FROM told
     CROSS JOIN the_session s
     CROSS JOIN lesson l
      JOIN requests r ON r.part = 'carrier'
    RETURNING id
), effect AS (
    INSERT INTO decisions.effects
           (attempt_id, item_id, opportunity_id, consumer, action, effective, destination, status,
            receipt, decided_at, delivered_at, deliveries)
    SELECT told.attempt, i.id, told.decision, 'lesson_supply', 'sent', 'true'::jsonb,
           'supplied_item:' || y.id, told.status,
           CASE WHEN told.status = 'delivered' THEN 'supplied_item:' || y.id END,
           now() - interval '50 seconds',
           CASE WHEN told.status = 'delivered' THEN now() - interval '40 seconds' END,
           CASE WHEN told.status = 'delivered' THEN 1 ELSE 0 END
      FROM told CROSS JOIN item i CROSS JOIN supply y
), used AS (
    INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id, created_at)
    SELECT 'toolu_' || told.attempt, r.id, 0, 'Bash', '{"command": "scripts/lint"}'::jsonb, s.id,
           now() - interval '30 seconds'
      FROM told
     CROSS JOIN the_session s
      JOIN requests r ON r.part = told.done_in
     WHERE told.applied
    RETURNING id
), judged AS (
    INSERT INTO memory.supplied_item_verdicts
           (supplied_item_id, verdict, model, rationale, input_text, hand_verdict, hand_checked_at)
    SELECT y.id, 'used', 'm', '', '', told.by_hand, now()
      FROM told CROSS JOIN supply y
     WHERE told.by_hand IS NOT NULL
)
INSERT INTO decisions.lesson_receipts
       (supplied_item_id, revision, verdict, available_at, writer, source, source_key, exposed_at,
        applicable, both_ways)
SELECT y.id, 1, CASE WHEN told.applied THEN 'used' ELSE 'not_applicable' END, now(), 'session',
       CASE WHEN told.applied THEN 'lesson_action_v1' ELSE 'lesson_moment_v1' END,
       CASE WHEN told.applied THEN 'tool:' || u.id ELSE 'turn:' || t.id END, now() - interval '40 seconds',
       told.applied, told.both_ways
  FROM told
 CROSS JOIN supply y
 CROSS JOIN turn t
  LEFT JOIN used u ON true
RETURNING supplied_item_id
