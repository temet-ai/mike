-- Run with psql on a fresh, disposable clone of the migrated test template.
-- Name the clone claude_proxy_test_aud_ followed by twelve lowercase hex digits.
\set ON_ERROR_STOP on
SELECT current_database() ~ '^claude_proxy_test_aud_[a-f0-9]{12}$' AS disposable \gset
\if :disposable
\else
    DO $$ BEGIN RAISE EXCEPTION 'Use a disposable audience test database'; END $$;
\endif
BEGIN;
SET LOCAL statement_timeout = '5s';
\ir language/test_sources.sql

INSERT INTO memory.lessons(project_id, session_id, source_turn_id, kind_id, text, topic, created_at)
SELECT :pid, :sid, :tid, id, 'Check the wiring', 'assigned later', '2025-01-05'
  FROM memory.lesson_kinds WHERE code = 'correction'
RETURNING id AS lesson, revision AS rev \gset
SELECT 'audience_' || :lesson AS question, 'lesson_family:' || :lesson AS family,
       'lesson:' || :lesson || '/rev:' || :rev AS subject \gset
INSERT INTO decisions.opportunities(id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
VALUES (gen_random_uuid(), 'lesson_audience', 'lesson_audience_v1', 'batch', 'batch', 'eligible', '2025-01-06', '2025-01-06')
RETURNING id AS asked \gset
INSERT INTO decisions.items(opportunity_id, question_key, axis, item_key, item_revision, group_key, position, target_type, options)
VALUES (:'asked', :'question', 'audience_*', :'subject', :rev, :'family', 0, 'choice', '["any","operator"]')
RETURNING id AS audience_item \gset
INSERT INTO decisions.snapshots(opportunity_id, state_hash, feature_version, features, sources)
VALUES (:'asked', 'sample', 'lesson_features_v1', jsonb_build_object(:'question', '{"kind_correction":1}'::jsonb),
        jsonb_build_array(jsonb_build_object('kind','lesson','id',:'lesson','revision',:'rev')));
INSERT INTO decisions.records(point, mode, question_set, question_set_hash, model_requested, state, questions, request_body, outcome)
VALUES ('lesson_audience','on','lesson_audience_v1','sample','local/test',
        jsonb_build_object('lessons', jsonb_build_object(:'lesson', '{"kind":"correction","text":"Check the wiring","topic":null}'::jsonb)),
        jsonb_build_object(:'question', '{"type":"choice","criteria":{"any":"either","operator":"interactive"}}'::jsonb), '{}', 'ok')
RETURNING id AS record \gset
INSERT INTO decisions.attempts(id, opportunity_id, role, origin, outcome, answerer, answerer_revision, record_id, asked_at)
VALUES (gen_random_uuid(), :'asked', 'active', 'fresh', 'answered', 'local/test', 'test', :record, now());

-- The later turn is in this same session. It cannot replace the source of a recorded lesson.
INSERT INTO workspace.session_notes(session_id, kind, status, tags, title, data)
SELECT :review_sid, 'decision_observations', 'done', ARRAY['decision-evidence'], 'audience',
       jsonb_build_object('version',1,'question','Who is it for?', 'observations',jsonb_build_array(
           jsonb_build_object('basis','prompt','turn_id',cited,'item_id',:audience_item,'target',target,'reason','wording')))
  FROM (VALUES (:tid,'any'),(:ntid,'operator')) AS citations(cited,target);

CREATE FUNCTION pg_temp.expect(ok boolean) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    IF ok IS NOT TRUE THEN RAISE EXCEPTION 'Audience proof assertion failed'; END IF;
END $$;

SELECT pg_temp.expect(count(*) = 1 AND bool_and(turn_id = :tid AND session_id = :sid AND record_id = :record))
  FROM decisions.audience_source_turns WHERE item_id = :audience_item;
SELECT pg_temp.expect(count(*) = 1 AND bool_and(turn_id = :tid AND target = 'any'))
  FROM decisions.session_observations WHERE item_id = :audience_item;
INSERT INTO decisions.learning_examples
       (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
        target, writer, source, source_key, revision, origins)
SELECT 'lesson_audience', 'lesson_audience_v1', 'audience_*', :'subject', :'family', :sid, '2025-01-06',
       available_at, '{"kind_correction":1}', target, 'session', 'session_observation_v1', 'item:' || item_id, 1,
       jsonb_build_array(jsonb_build_object('kind','turn','id',turn_id::text,'digest',citation_digest),
                         jsonb_build_object('kind','session_note','id',note_id::text,'digest',note_digest))
  FROM decisions.session_observations WHERE item_id = :audience_item
RETURNING id AS example \gset
SELECT pg_temp.expect(decisions.learning_example_stands(:example) AND role = 'fit' AND NOT whole_point)
  FROM decisions.learning_evidence WHERE id = :example \gset

PREPARE refused AS
SELECT pg_temp.expect(NOT EXISTS (SELECT 1 FROM decisions.audience_source_turns WHERE item_id = :audience_item)
               AND NOT EXISTS (SELECT 1 FROM decisions.session_observations WHERE item_id = :audience_item)
               AND NOT decisions.learning_example_stands(:example));
SAVEPOINT original;
UPDATE memory.lessons SET text = 'changed' WHERE id = :lesson;
EXECUTE refused;
ROLLBACK TO original;
UPDATE memory.lessons SET revision = revision + 1 WHERE id = :lesson;
EXECUTE refused;
ROLLBACK TO original;
UPDATE memory.lessons SET session_id = :review_sid WHERE id = :lesson;
EXECUTE refused;
ROLLBACK TO original;
UPDATE memory.operator_turns SET closed_at = '2025-01-08' WHERE id = :tid;
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.items SET item_key = 'lesson:0/rev:1' WHERE id = :audience_item;
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.items SET group_key = 'other_family' WHERE id = :audience_item;
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.items SET session_id = :review_sid WHERE id = :audience_item;
EXECUTE refused;
ROLLBACK TO original;
INSERT INTO projects.projects(project_path,display_name) VALUES ('test/another','another')
RETURNING id AS other_project \gset
UPDATE decisions.records SET project_id = :other_project WHERE id = :record;
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.snapshots SET sources = '[]' WHERE opportunity_id = :'asked';
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.snapshots SET sources = sources || jsonb_build_array(jsonb_build_object(
    'kind','lesson','id',:'lesson','revision','0')) WHERE opportunity_id = :'asked';
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.snapshots SET cut = ARRAY['lesson'] WHERE opportunity_id = :'asked';
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.records SET text_withdrawn_at = now() WHERE id = :record;
EXECUTE refused;
ROLLBACK TO original;
UPDATE decisions.records SET state = '{}' WHERE id = :record;
EXECUTE refused;
ROLLBACK TO original;
INSERT INTO decisions.learning_reserved_groups(group_key, reason) VALUES (:'family', 'test');
EXECUTE refused;
ROLLBACK TO original;
INSERT INTO decisions.learning_reserved_groups(group_key, reason) VALUES (decisions.learning_group(:sid), 'test');
EXECUTE refused;
ROLLBACK TO original;
INSERT INTO eval.population_exclusions(session_id, operator_turn_id, reason, import_batch_id)
VALUES (:sid,:tid,'scratch_project',1);
EXECUTE refused;
ROLLBACK TO original;
UPDATE memory.operator_turns SET user_prompt = 'different request' WHERE id = :tid;
SELECT pg_temp.expect(NOT decisions.learning_example_stands(:example)
                  AND NOT EXISTS (SELECT 1 FROM decisions.session_observations WHERE item_id = :audience_item));
ROLLBACK TO original;
SELECT pg_temp.expect(decisions.learning_example_stands(:example));
DEALLOCATE refused;
ROLLBACK;
