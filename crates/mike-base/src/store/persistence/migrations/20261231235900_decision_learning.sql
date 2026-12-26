-- #718: mike fits small models of its own on what really happened after a decision, tests each on newer
-- cases it never saw, and puts one in force only where it does better than what answers today. The
-- examples, the fits, their figures, and every change of what is in force are kept, so that a fit can be
-- repeated, compared and taken back.
--
-- Every change is additive: a binary older than this migration keeps serving.

SET LOCAL lock_timeout = '10s';

CREATE OR REPLACE FUNCTION decisions.learning_axis(question_key text)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT regexp_replace(question_key, '[0-9]+', '*', 'g')
$$;

COMMENT ON FUNCTION decisions.learning_axis(text) IS
    'The question a key of decisions.records.questions asks, without the item it asks it about: lesson_3302 is lesson_*.';

CREATE OR REPLACE FUNCTION decisions.learning_group(of_session bigint)
RETURNS text LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH RECURSIVE line AS (
        SELECT s.id, s.parent_session_id, 0 AS depth
          FROM sessions.sessions s WHERE s.id = of_session
        UNION ALL
        SELECT p.id, p.parent_session_id, line.depth + 1
          FROM line JOIN sessions.sessions p ON p.id = line.parent_session_id
         WHERE line.depth < 50
    )
    SELECT 'session:' || coalesce((SELECT id FROM line ORDER BY depth DESC LIMIT 1), of_session)
$$;

COMMENT ON FUNCTION decisions.learning_group(bigint) IS
    'The group of a session: its oldest ancestor, so that a session and what was forked or resumed from it are never on both sides of a test.';

CREATE TABLE IF NOT EXISTS decisions.learning_sources (
    point    text    NOT NULL CHECK (btrim(point) <> ''),
    axis     text    NOT NULL DEFAULT '*' CHECK (btrim(axis) <> ''),
    source   text    NOT NULL CHECK (btrim(source) <> ''),
    version  integer NOT NULL CHECK (version > 0),
    writer   text    NOT NULL CHECK (writer IN ('operator', 'git', 'session', 'code')),
    role     text    NOT NULL CHECK (role IN ('fit', 'test_only', 'review')),
    observes text    NOT NULL CHECK (btrim(observes) <> ''),
    reason   text    NOT NULL CHECK (btrim(reason) <> ''),
    whole_point boolean NOT NULL DEFAULT true,
    PRIMARY KEY (point, axis, source)
);

COMMENT ON TABLE decisions.learning_sources IS
    'Which sources of learning examples count, per point and question. A source without a row is not used. axis * covers every question of the point that has no row of its own for the source.';
COMMENT ON COLUMN decisions.learning_sources.role IS
    'fit: trains, calibrates and tests. test_only: scored apart and never fitted, and its groups are kept out of fitting at every point. review: kept, and used for nothing.';
COMMENT ON COLUMN decisions.learning_sources.whole_point IS
    'False for a source that proves only cases that are easier or harder than what the point is really asked. Such cases train and are reported, and no model goes in force on them.';
COMMENT ON COLUMN decisions.learning_sources.observes IS
    'The event the source reads, and why it does not depend on what mike answered.';

CREATE TABLE IF NOT EXISTS decisions.learning_policies (
    point              text             NOT NULL CHECK (btrim(point) <> ''),
    axis               text             NOT NULL DEFAULT '*' CHECK (btrim(axis) <> ''),
    min_gain           double precision NOT NULL DEFAULT 0.02 CHECK (min_gain >= 0 AND min_gain < 1),
    protected          text[],
    critical           text[]           NOT NULL DEFAULT '{}',
    never_wrongly      text[]           NOT NULL DEFAULT '{}',
    error_costs        jsonb            NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(error_costs) = 'object'),
    cutoffs            jsonb            CHECK (jsonb_typeof(cutoffs) = 'object'),
    whole_call         boolean          NOT NULL DEFAULT false,
    min_test_groups    integer          NOT NULL DEFAULT 30 CHECK (min_test_groups >= 10),
    min_class_examples integer          NOT NULL DEFAULT 20 CHECK (min_class_examples >= 5),
    min_confidence     double precision CHECK (min_confidence > 0 AND min_confidence < 1),
    speed_margin       double precision CHECK (speed_margin > 0 AND speed_margin <= 0.05),
    PRIMARY KEY (point, axis)
);

COMMENT ON TABLE decisions.learning_policies IS
    'What a fitted model has to show before it answers at a point. A point without a row has the defaults. Each run keeps the policy it was judged by.';
COMMENT ON COLUMN decisions.learning_policies.protected IS
    'The true answers on which the fitted model may not lose a single case, net, against what answers today. The others may. NULL: none is named, and then no answer may lose more than min_gain of its cases.';
COMMENT ON COLUMN decisions.learning_policies.critical IS
    'The true answers that may never be missed. One such mistake in a test keeps a model out, and one proven mistake in use takes it out at once.';
COMMENT ON COLUMN decisions.learning_policies.never_wrongly IS
    'The answers that may never be given where another one is right: a permission, or a proof. Treated like critical.';
COMMENT ON COLUMN decisions.learning_policies.cutoffs IS
    'The chance each answer must be above before every caller of the question acts on it, by answer; * covers the rest. A caller that reads a yes from 0.3 on acts on a no only above 0.7. A fitted model leaves a case below it to today''s model. NULL: nobody has said, and then none goes live.';
COMMENT ON COLUMN decisions.learning_policies.whole_call IS
    'The caller compares the answers of one call with each other, so they must come from one answerer: a fitted model answers the whole call or none of it, and the comparison reads whole calls with the caller''s own rule instead of cut-offs.';
COMMENT ON COLUMN decisions.learning_policies.error_costs IS
    'What missing an answer costs, by the true answer. An answer without an entry costs 1.';

COMMENT ON COLUMN decisions.learning_policies.speed_margin IS
    'The most quality that may be lost, at the lower end of the 95% interval, for an answer from memory in place of a call to a model. NULL: a faster answer alone is no reason.';

CREATE TABLE IF NOT EXISTS decisions.learning_reserved_groups (
    group_key   text        PRIMARY KEY CHECK (btrim(group_key) <> ''),
    reason      text        NOT NULL CHECK (btrim(reason) <> ''),
    reserved_at timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE decisions.learning_reserved_groups IS
    'Groups whose examples never train or calibrate a model, at any point.';

INSERT INTO decisions.learning_reserved_groups (group_key, reason)
SELECT DISTINCT decisions.learning_group(session_id), 'its turns were labelled by hand before 27 Dec 2026'
  FROM (SELECT DISTINCT session_id FROM eval.labels) AS labelled
ON CONFLICT (group_key) DO NOTHING;

CREATE TABLE IF NOT EXISTS decisions.learning_examples (
    id           bigint      GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    point        text        NOT NULL CHECK (btrim(point) <> ''),
    variant      text        NOT NULL CHECK (btrim(variant) <> ''),
    axis         text        NOT NULL CHECK (btrim(axis) <> '' AND axis !~ '[0-9]'),
    item_key     text        NOT NULL CHECK (btrim(item_key) <> ''),
    group_key    text        NOT NULL CHECK (btrim(group_key) <> ''),
    session_id   bigint,
    decided_at   timestamptz NOT NULL,
    available_at timestamptz NOT NULL,
    features     jsonb       NOT NULL CHECK (jsonb_typeof(features) = 'object'),
    target       text        NOT NULL CHECK (btrim(target) <> ''),
    incumbent    text,
    ask          jsonb       CHECK (ask IS NULL OR jsonb_typeof(ask) = 'object'),
    writer       text        NOT NULL CHECK (writer IN ('operator', 'git', 'session', 'code')),
    source       text        NOT NULL CHECK (btrim(source) <> ''),
    source_version integer  NOT NULL DEFAULT 1 CHECK (source_version > 0),
    source_key   text        NOT NULL CHECK (btrim(source_key) <> ''),
    revision     integer     NOT NULL CHECK (revision > 0),
    withdrawn    boolean     NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (point, variant, axis, item_key, source, source_version, source_key, revision)
);

CREATE INDEX IF NOT EXISTS learning_examples_by_question
    ON decisions.learning_examples (point, variant, axis, decided_at);
CREATE INDEX IF NOT EXISTS learning_examples_by_source
    ON decisions.learning_examples (point, source, decided_at);

COMMENT ON TABLE decisions.learning_examples IS
    'What a decision knew and what turned out to be right, one row per item, question and piece of evidence. A row never changes: a correction is the next revision, and withdrawn takes the evidence back. The writers are the operator, git, a session''s later acts and rules in code. No model''s answer is ever a target.';
COMMENT ON COLUMN decisions.learning_examples.variant IS
    'The question set with its version. Models are never carried from one version to another.';
COMMENT ON COLUMN decisions.learning_examples.group_key IS
    'The independent unit. A group is in one part of a test only.';
COMMENT ON COLUMN decisions.learning_examples.available_at IS
    'When the target could first be known. A fit never uses a target that was not known at its cutoff.';
COMMENT ON COLUMN decisions.learning_examples.incumbent IS
    'What mike really answered then. NULL: it was not asked.';
COMMENT ON COLUMN decisions.learning_examples.source_version IS
    'The version of the extractor that wrote the row. A row counts only while decisions.learning_sources allows that version, so rows of an older extractor never pass for a newer one''s.';
COMMENT ON COLUMN decisions.learning_examples.ask IS
    'Where incumbent is NULL: the state and the questions, so that the model that answers today can be asked on the test cases.';

CREATE OR REPLACE FUNCTION decisions.learning_example_stays()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'decisions.learning_examples rows do not change: insert the next revision'
        USING ERRCODE = 'integrity_constraint_violation';
END $$;

DROP TRIGGER IF EXISTS trg_learning_examples_stay ON decisions.learning_examples;
CREATE TRIGGER trg_learning_examples_stay
BEFORE UPDATE ON decisions.learning_examples
FOR EACH ROW EXECUTE FUNCTION decisions.learning_example_stays();

CREATE OR REPLACE FUNCTION mike.notify_row_changed_learning_examples()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM added) THEN
        PERFORM pg_notify('proxy.row_changed', json_build_object(
            'table', 'learning_examples', 'id', '', 'session_id', NULL, 'op', 'INSERT')::text);
    END IF;
    RETURN NULL;
END $$;

DROP TRIGGER IF EXISTS trg_learning_examples_row_changed ON decisions.learning_examples;
CREATE TRIGGER trg_learning_examples_row_changed
AFTER INSERT ON decisions.learning_examples
REFERENCING NEW TABLE AS added
FOR EACH STATEMENT EXECUTE FUNCTION mike.notify_row_changed_learning_examples();

CREATE OR REPLACE VIEW decisions.learning_evidence AS
SELECT e.id, e.point, e.variant, e.axis, e.item_key, e.group_key, e.session_id, e.decided_at,
       e.available_at, e.features, e.target, e.incumbent, e.ask, e.writer, e.source,
       e.source_version, e.source_key, e.revision, e.created_at, s.role, s.whole_point,
       CASE WHEN e.target_changed THEN greatest(e.available_at, e.created_at)
            ELSE e.available_at END AS known_at
  FROM (SELECT DISTINCT ON (point, variant, axis, item_key, source, source_version, source_key) x.*,
               bool_or(x.target <> x.last_target) OVER same_evidence AS target_changed
          FROM (SELECT y.*,
                       last_value(y.target) OVER (
                           PARTITION BY point, variant, axis, item_key, source, source_version, source_key
                           ORDER BY revision
                           ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS last_target
                  FROM decisions.learning_examples y) x
        WINDOW same_evidence AS (
                   PARTITION BY point, variant, axis, item_key, source, source_version, source_key)
         ORDER BY point, variant, axis, item_key, source, source_version, source_key, revision DESC) e
  JOIN LATERAL (
        SELECT l.role, l.version, l.writer, l.whole_point
          FROM decisions.learning_sources l
         WHERE l.point = e.point AND l.source = e.source AND l.axis IN (e.axis, '*')
         ORDER BY l.axis = '*'
         LIMIT 1) s ON s.writer = e.writer AND s.version = e.source_version
 WHERE NOT e.withdrawn AND s.role <> 'review';

COMMENT ON VIEW decisions.learning_evidence IS
    'The examples that count now: the newest revision of each piece of evidence, not withdrawn, from a source that decisions.learning_sources allows for that writer and version. known_at is when its target could first be used: a target that was corrected later is known from the correction on.';

CREATE OR REPLACE FUNCTION decisions.learning_call(
    of_point text, of_variant text, of_axis text, of_item text, decided timestamptz, whole boolean)
RETURNS jsonb LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT jsonb_build_object(
               'state', coalesce(n.state, r.state)
                        || CASE WHEN n.features = '{}' THEN '{}'
                                ELSE jsonb_build_object('_learning', coalesce(asked.numbers, '{}')) END,
               'questions', asked.questions,
               'question_key', i.question_key)
      FROM decisions.items i
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      JOIN decisions.snapshots n ON n.opportunity_id = o.id
      JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
      JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
     CROSS JOIN LATERAL (
           SELECT jsonb_object_agg(q.key, q.value) AS questions,
                  jsonb_object_agg(q.key, n.features -> q.key)
                      FILTER (WHERE n.features ? q.key) AS numbers
             FROM jsonb_each(r.questions) q
            WHERE whole OR q.key = i.question_key
               OR decisions.learning_axis(q.key) <> i.axis) asked
     WHERE i.item_key = of_item AND i.axis = of_axis
       AND o.point = of_point AND o.variant = of_variant
       AND r.questions ? i.question_key
       AND jsonb_typeof(coalesce(n.state, r.state)) = 'object'
     ORDER BY abs(extract(epoch FROM o.first_asked_at - decided)), a.asked_at DESC, a.id
     LIMIT 1
$$;

COMMENT ON FUNCTION decisions.learning_call(text, text, text, text, timestamptz, boolean) IS
    'The kept call in which mike decided about an item: its facts with the numbers, its questions, and which of them was about the item. whole: every question of the call; otherwise the item''s own and those of another kind, which some callers read beside it. NULL: no call was kept.';

CREATE TABLE IF NOT EXISTS decisions.learning_replays (
    example_id  bigint      NOT NULL REFERENCES decisions.learning_examples (id) ON DELETE CASCADE,
    model       text        NOT NULL CHECK (btrim(model) <> ''),
    answer      text,
    error       text,
    latency_ms  integer     CHECK (latency_ms >= 0),
    answered_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (example_id, model),
    CHECK (num_nonnulls(answer, error) = 1)
);

COMMENT ON TABLE decisions.learning_replays IS
    'What the model that answers today said on a test case it was never asked about live. It only stands beside a fitted model in a comparison.';

COMMENT ON COLUMN decisions.learning_replays.model IS
    'The model with its corrections, and the version of the caller''s rule that turns its answers into what mike does.';

CREATE TABLE IF NOT EXISTS decisions.learning_artifacts (
    id         bigint      GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    point      text        NOT NULL,
    variant    text        NOT NULL,
    axis       text        NOT NULL,
    digest     text        NOT NULL CHECK (digest ~ '^[0-9a-f]{64}$'),
    format     integer     NOT NULL CHECK (format > 0),
    model      jsonb       NOT NULL CHECK (jsonb_typeof(model) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, point, variant, axis)
);

COMMENT ON TABLE decisions.learning_artifacts IS
    'The fitted models, with their input names, weights, calibration and the confidence from which they decide. digest is the SHA-256 of the model as mike writes it.';

CREATE TABLE IF NOT EXISTS decisions.learning_runs (
    id              bigint      GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    point           text        NOT NULL,
    variant         text        NOT NULL,
    axis            text        NOT NULL,
    manifest_digest text        NOT NULL CHECK (manifest_digest ~ '^[0-9a-f]{64}$'),
    train_ids       bigint[]    NOT NULL,
    calibration_ids bigint[]    NOT NULL,
    test_ids        bigint[]    NOT NULL,
    reserved_ids    bigint[]    NOT NULL,
    windows         jsonb       NOT NULL,
    counts          jsonb       NOT NULL,
    policy          jsonb       NOT NULL,
    metrics         jsonb       NOT NULL DEFAULT '{}',
    decision        text        NOT NULL CHECK (decision IN ('activated', 'kept', 'insufficient')),
    reason          text        NOT NULL CHECK (btrim(reason) <> ''),
    artifact_id     bigint,
    compared_with   bigint,
    code_version    text        NOT NULL,
    machine_uuid    uuid,
    started_at      timestamptz NOT NULL,
    finished_at     timestamptz NOT NULL DEFAULT now(),
    CHECK ((decision = 'insufficient') = (artifact_id IS NULL)),
    UNIQUE (id, point, variant, axis),
    FOREIGN KEY (artifact_id, point, variant, axis)
        REFERENCES decisions.learning_artifacts (id, point, variant, axis),
    FOREIGN KEY (compared_with, point, variant, axis)
        REFERENCES decisions.learning_artifacts (id, point, variant, axis)
);
CREATE INDEX IF NOT EXISTS learning_runs_artifact
    ON decisions.learning_runs (artifact_id, point, variant, axis);
CREATE INDEX IF NOT EXISTS learning_runs_compared_with
    ON decisions.learning_runs (compared_with, point, variant, axis);

CREATE INDEX IF NOT EXISTS learning_runs_newest
    ON decisions.learning_runs (point, variant, axis, id DESC);

COMMENT ON TABLE decisions.learning_runs IS
    'Every fit and every time one was not possible: the exact examples on each side, the figures, the decision and why. A fit that lost stays here with its model.';
COMMENT ON COLUMN decisions.learning_runs.compared_with IS
    'The fitted model that was in force. NULL: mike''s usual answer.';

CREATE TABLE IF NOT EXISTS decisions.learning_activations (
    id           bigint      GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    point        text        NOT NULL,
    variant      text        NOT NULL,
    axis         text        NOT NULL,
    artifact_id  bigint,
    previous_id  bigint,
    cause        text        NOT NULL CHECK (cause IN
                     ('better', 'faster', 'worse_in_use', 'unreadable', 'evidence_withdrawn', 'by_hand')),
    reason       text        NOT NULL CHECK (btrim(reason) <> ''),
    run_id       bigint,
    activated_at timestamptz NOT NULL DEFAULT now(),
    CHECK (artifact_id IS DISTINCT FROM previous_id),
    CHECK (cause NOT IN ('better', 'faster') OR artifact_id IS NOT NULL),
    FOREIGN KEY (artifact_id, point, variant, axis)
        REFERENCES decisions.learning_artifacts (id, point, variant, axis),
    FOREIGN KEY (previous_id, point, variant, axis)
        REFERENCES decisions.learning_artifacts (id, point, variant, axis),
    FOREIGN KEY (run_id, point, variant, axis)
        REFERENCES decisions.learning_runs (id, point, variant, axis)
);
CREATE INDEX IF NOT EXISTS learning_activations_artifact
    ON decisions.learning_activations (artifact_id, point, variant, axis);
CREATE INDEX IF NOT EXISTS learning_activations_previous
    ON decisions.learning_activations (previous_id, point, variant, axis);
CREATE INDEX IF NOT EXISTS learning_activations_run
    ON decisions.learning_activations (run_id, point, variant, axis);

CREATE INDEX IF NOT EXISTS learning_activations_newest
    ON decisions.learning_activations (point, variant, axis, id DESC);

COMMENT ON TABLE decisions.learning_activations IS
    'Each change of the fitted model in force. The newest row of a point, variant and axis counts. artifact_id NULL: none, so mike''s usual answer. After by_hand with no artifact, no fit puts a model in force until one is put in force by hand.';

DROP TRIGGER IF EXISTS trg_learning_activations_config_changed ON decisions.learning_activations;
CREATE TRIGGER trg_learning_activations_config_changed
AFTER INSERT ON decisions.learning_activations
FOR EACH STATEMENT EXECUTE FUNCTION config.notify_config_changed();

CREATE OR REPLACE VIEW decisions.learning_in_force AS
SELECT a.*
  FROM (SELECT DISTINCT ON (point, variant, axis) *
          FROM decisions.learning_activations
         ORDER BY point, variant, axis, id DESC) a
 WHERE a.artifact_id IS NOT NULL;

COMMENT ON VIEW decisions.learning_in_force IS
    'The fitted model that answers now, per point, question set and question.';

CREATE TABLE IF NOT EXISTS decisions.learning_loads (
    machine_uuid uuid        NOT NULL,
    point        text        NOT NULL,
    variant      text        NOT NULL,
    axis         text        NOT NULL,
    artifact_id  bigint,
    status       text        NOT NULL CHECK (status IN ('loaded', 'corrupt', 'too_new', 'stopped')),
    error        text,
    loaded_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_uuid, point, variant, axis),
    CHECK ((status IN ('corrupt', 'too_new')) = (error IS NOT NULL)),
    CHECK ((status = 'stopped') = (artifact_id IS NULL)),
    FOREIGN KEY (artifact_id, point, variant, axis)
        REFERENCES decisions.learning_artifacts (id, point, variant, axis)
);
CREATE INDEX IF NOT EXISTS learning_loads_artifact
    ON decisions.learning_loads (artifact_id, point, variant, axis);

COMMENT ON TABLE decisions.learning_loads IS
    'What each machine made of the fitted model in force, per point, question set and question. corrupt: its digest or its numbers are wrong, and the model before it is put back. too_new: that machine runs an older mike, which goes on without it. stopped: nothing is in force there any more.';
