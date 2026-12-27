BEGIN;
SET LOCAL session_replication_role = replica;
INSERT INTO memory.operator_turns
       (id, session_id, project_id, start_request_id, end_request_id, created_at, opened_by, user_prompt)
OVERRIDING SYSTEM VALUE
SELECT t.id, s.id, s.project_id, t.id, t.id, now() - interval '1 hour', t.opened_by, t.words
  FROM (VALUES (81, 'operator', 'reject directive 4'),
               (82, 'agent', 'accept directive 5'),
               (83, 'operator', 'reject directive 6'),
               (84, 'operator', 'reject directive 7'),
               (85, 'operator', 'words')) AS t (id, opened_by, words)
 CROSS JOIN (SELECT id, project_id FROM sessions.sessions ORDER BY id LIMIT 1) s;
INSERT INTO memory.turn_facts
       (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
        prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
        interrupted, close_cause, ended_on, ended_on_version)
SELECT t.id, t.session_id, 'test', now(), t.id, 'genuine', 'genuine', 'pending', 'pending', 0, 0, false, false,
       'next_prompt', 'report', 'test'
  FROM memory.operator_turns t;
INSERT INTO memory.directive_proposals
       (id, source, scope, project_id, class, polarity, status, proposed_kind, proposed_text,
        evidence_count, session_count, first_evidence_at, last_evidence_at, window_days, rollup_id,
        proposer_version, decided_at, approved_text)
OVERRIDING SYSTEM VALUE
SELECT p.id, 'repeated_directive', 'project', s.project_id, p.class, 'allow', p.status, 'preference', 'words', 3, 2,
       now(), now(), 30, 1, 'test', now(), CASE WHEN p.status = 'approved' THEN 'words' END
  FROM (VALUES (4, 'push', 'rejected'), (5, 'commit', 'approved'),
               (6, 'merge', 'rejected'), (7, 'deploy', 'approved')) AS p (id, class, status)
 CROSS JOIN (SELECT id, project_id FROM sessions.sessions ORDER BY id LIMIT 1) s;
INSERT INTO memory.directive_proposal_evidence (proposal_id, kind, ref_id, operator_turn_id, session_id, observed_at)
SELECT n, 'dossier_entry', n, t.id, t.session_id, now()
  FROM generate_series(4, 7) n
 CROSS JOIN memory.operator_turns t
 WHERE t.id = 85;
INSERT INTO memory.proposal_impressions (list, subject, position, ordering, chance, accept, shown_at)
VALUES (gen_random_uuid(), 'directive:4', 1, 'shuffled', 0.5, NULL, now() - interval '2 hours'),
       (gen_random_uuid(), 'directive:6', 2, 'suggested', 1, 0.7, now() - interval '2 hours');
WITH asks AS (
    SELECT jsonb_object_agg('directive_' || n, jsonb_build_object(
               'type', 'choice', 'instructions', 'directive proposal ' || n || '?',
               'criteria', '{"accept": "a", "reject": "r", "duplicate": "d"}'::jsonb)) AS questions,
           jsonb_build_object('proposals', jsonb_agg(jsonb_build_object('id', n, 'evidence_count', n))) AS state,
           jsonb_object_agg('directive_' || n, jsonb_build_object('evidence_count', n)) AS features
      FROM generate_series(4, 7) n
), recorded AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions, request_body, outcome)
    SELECT 'proposal_order', 'on', 'proposal_order_v1', 'h', 'test', state, questions, '{}', 'ok' FROM asks
    RETURNING id
), asked AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, mode, eligibility, first_asked_at, known_until)
    VALUES (gen_random_uuid(), 'proposal_order', 'proposal_order_v1', 'facts:t', 'facts:t', 'on',
            'eligible', now() - interval '3 hours', now() - interval '3 hours')
    RETURNING id
), facts AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
    SELECT a.id, 'typed', q.features FROM asked a CROSS JOIN asks q
), tried AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at, record_id)
    SELECT gen_random_uuid(), a.id, 'active', 'fresh', 'answered', 'test', 'test', now() - interval '3 hours', r.id
      FROM asked a CROSS JOIN recorded r
)
INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type, options)
SELECT a.id, 'directive_' || n, 'directive_*', 'review:directive:' || n, n - 4, 'choice',
       '["accept", "duplicate", "reject"]'
  FROM asked a CROSS JOIN generate_series(4, 7) n;
COMMIT;
