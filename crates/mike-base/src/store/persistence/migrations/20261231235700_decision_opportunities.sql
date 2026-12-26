-- #718: every time a decision was due, what it was about, which method answered each part, and what
-- the caller did with it. decisions.records keeps one row per call to a model. These tables also hold
-- the decisions no model was called for, and one row per item where a call asked about several.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS decisions.opportunities (
    id               uuid        PRIMARY KEY,
    point            text        NOT NULL CHECK (point ~ '^[a-z][a-z0-9_]{1,62}$'),
    variant          text        NOT NULL CHECK (btrim(variant) <> ''),
    subject_key      text        NOT NULL CHECK (btrim(subject_key) <> ''),
    group_key        text        NOT NULL CHECK (btrim(group_key) <> ''),
    trigger          text,
    mode             text        NOT NULL DEFAULT 'on' CHECK (mode IN ('on', 'shadow')),
    eligibility      text        NOT NULL CHECK (eligibility IN (
                                     'eligible', 'policy_skip', 'settled_by_rule', 'no_candidates',
                                     'evidence_missing')),
    reason           text,
    parent_id        uuid,
    session_id       bigint,
    operator_turn_id bigint,
    request_id       bigint,
    evaluation_uuid  uuid,
    intervention_uuid uuid,
    fleet_run_id     bigint,
    seat             text,
    message_uuid     uuid,
    check_receipt_id bigint,
    commit_sha       text,
    project_id       bigint,
    client           text,
    role             text,
    first_asked_at   timestamptz NOT NULL,
    known_until      timestamptz NOT NULL,
    origin           text        NOT NULL DEFAULT 'live' CHECK (origin IN ('live', 'backfill')),
    machine_uuid     uuid,
    CONSTRAINT opportunities_reason_when_not_asked CHECK (eligibility = 'eligible' OR reason IS NOT NULL),
    CONSTRAINT opportunities_nothing_later_known CHECK (known_until <= first_asked_at + interval '1 minute')
);

CREATE INDEX IF NOT EXISTS idx_opportunities_point_asked
    ON decisions.opportunities (point, first_asked_at);
CREATE INDEX IF NOT EXISTS idx_opportunities_session_asked
    ON decisions.opportunities (session_id, first_asked_at) WHERE session_id IS NOT NULL;

COMMENT ON TABLE decisions.opportunities IS
    'One row each time a decision was due: about one subject, with one set of facts. The id is made from the point, the question set, the subject and the facts, so asking again about the same thing finds the same row and a retry never counts as a second decision.';
COMMENT ON COLUMN decisions.opportunities.eligibility IS
    'eligible: the decider was asked, whatever came of it. policy_skip: the rules on whose sessions a point acts left it alone (reason says which). settled_by_rule: code had the answer without a model (reason names the rule). no_candidates: there was nothing to choose from. evidence_missing: a fact the question needs was not there. A point that is switched off writes no row here; decisions.passed_over counts each time a caller wanted it (point_off, or layer_off while all decisions are off).';
COMMENT ON COLUMN decisions.opportunities.mode IS
    'on as soon as the point was asked about these facts while it was on, else shadow. In shadow nothing acts on the answer.';
COMMENT ON COLUMN decisions.opportunities.known_until IS
    'The latest moment from which a fact in the snapshot may come. Nothing learned later belongs in the features of this decision.';
COMMENT ON COLUMN decisions.opportunities.group_key IS
    'What must stay together when examples are split: session:<id>, else task, thread, change or the subject itself.';

CREATE TABLE IF NOT EXISTS decisions.items (
    id             bigint  GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    opportunity_id uuid    NOT NULL REFERENCES decisions.opportunities (id) ON DELETE RESTRICT,
    question_key   text    NOT NULL CHECK (btrim(question_key) <> ''),
    axis           text    NOT NULL CHECK (btrim(axis) <> ''),
    item_key       text    NOT NULL CHECK (btrim(item_key) <> ''),
    item_revision  text,
    position       integer NOT NULL CHECK (position >= 0),
    target_type    text    NOT NULL CHECK (target_type IN ('yes_no', 'choice', 'score')),
    options        jsonb,
    question_hash  text,
    left_out_by    text    CHECK (btrim(left_out_by) <> ''),
    score          double precision,
    session_id     bigint,
    operator_turn_id bigint,
    request_id     bigint,
    group_key      text    CHECK (btrim(group_key) <> ''),
    CONSTRAINT items_one_per_question UNIQUE (opportunity_id, question_key),
    CONSTRAINT items_with_their_opportunity UNIQUE (id, opportunity_id)
);

CREATE INDEX IF NOT EXISTS idx_decision_items_key ON decisions.items (item_key);

COMMENT ON TABLE decisions.items IS
    'One row per question about one thing. A call about four lessons with two questions each has eight rows. A candidate that a filter dropped before the question was asked has a row too, with the filter in left_out_by.';
COMMENT ON COLUMN decisions.items.axis IS
    'The question key with every run of digits as *, as decisions.learning_examples.axis: lesson_1462 is lesson_*.';
COMMENT ON COLUMN decisions.items.item_key IS
    'The one thing judged, as decisions.learning_examples.item_key: turn:55, or request:7/lesson:1462 where one subject has several items.';
COMMENT ON COLUMN decisions.items.session_id IS
    'The session this item belongs to, when a call asks about things of several sessions. NULL: that of the opportunity. The same goes for the turn, the request and the group.';
COMMENT ON COLUMN decisions.items.options IS
    'For a choice the answers that were on offer, in the order of the question. For a score the number of levels. NULL for yes or no.';

CREATE TABLE IF NOT EXISTS decisions.snapshots (
    opportunity_id  uuid    PRIMARY KEY REFERENCES decisions.opportunities (id) ON DELETE RESTRICT,
    state_hash      text    NOT NULL,
    state           jsonb,
    questions       jsonb   CHECK (jsonb_typeof(questions) = 'object'),
    features        jsonb   NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(features) = 'object'),
    sources         jsonb   NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(sources) = 'array'),
    missing         text[]  NOT NULL DEFAULT '{}',
    cut             text[]  NOT NULL DEFAULT '{}',
    feature_version text,
    encoder         text
);

COMMENT ON TABLE decisions.snapshots IS
    'The facts one decision was made from. The row is written once and never changed.';
COMMENT ON COLUMN decisions.snapshots.state IS
    'The facts, only when no row of decisions.records holds them. The view decisions.decided_items reads whichever of the two has them. A decision that was skipped by policy keeps the hash alone.';
COMMENT ON COLUMN decisions.snapshots.questions IS
    'The questions, by key, that a rule or a fitted model answered alone, so that no row of decisions.records holds them.';
COMMENT ON COLUMN decisions.snapshots.features IS
    'The numbers a caller gave beside the facts, by question key (state._learning). They are never part of a prompt.';
COMMENT ON COLUMN decisions.snapshots.sources IS
    'What the facts were read from: [{"kind", "id", "revision", "happened_at", "available_at"}].';

CREATE TABLE IF NOT EXISTS decisions.attempts (
    id                uuid        PRIMARY KEY,
    opportunity_id    uuid        NOT NULL REFERENCES decisions.opportunities (id) ON DELETE RESTRICT,
    role              text        NOT NULL CHECK (role IN ('active', 'comparison')),
    origin            text        NOT NULL CHECK (origin IN ('fresh', 'reused', 'kept', 'rule')),
    outcome           text        NOT NULL CHECK (outcome IN (
                                      'answered', 'partly_answered', 'timeout', 'http_error',
                                      'transport_error', 'schema_error', 'refused', 'breaker_open',
                                      'cancelled')),
    error             text,
    answerer          text        NOT NULL,
    answerer_revision text        NOT NULL,
    record_id         bigint      REFERENCES decisions.records (id) ON DELETE RESTRICT,
    reused_record_id  bigint      REFERENCES decisions.records (id) ON DELETE RESTRICT,
    thresholds        jsonb       NOT NULL DEFAULT '{}'::jsonb,
    asked_at          timestamptz NOT NULL,
    took_ms           integer     CHECK (took_ms >= 0),
    deadline_ms       integer     CHECK (deadline_ms >= 0),
    timing            jsonb       CHECK (jsonb_typeof(timing) = 'object'),
    machine_uuid      uuid,
    CONSTRAINT attempts_with_their_opportunity UNIQUE (id, opportunity_id)
);

CREATE INDEX IF NOT EXISTS idx_attempts_opportunity ON decisions.attempts (opportunity_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_attempts_record
    ON decisions.attempts (record_id) WHERE record_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_attempts_reused_record
    ON decisions.attempts (reused_record_id) WHERE reused_record_id IS NOT NULL;

COMMENT ON TABLE decisions.attempts IS
    'One row each time an answer was sought for an opportunity. comparison: a point in shadow, whose answer nothing acts on.';
COMMENT ON COLUMN decisions.attempts.origin IS
    'fresh: asked now. reused: an earlier answer to the same facts was read from decisions.records (reused_record_id). kept: the answer this run of a scoped job had already received. rule: code answered.';
COMMENT ON COLUMN decisions.attempts.timing IS
    'Microseconds measured while a fit or the rule of the caller answered without a call: elapsed_us from the start of the lookup until the answer stood, lookup_us, fallback_us for the rule, and how many questions were decided and remaining. NULL where decisions.records holds them (usage.fit_timing) or nothing was measured. Such an attempt has no deadline_ms, because its caller has none.';
COMMENT ON COLUMN decisions.attempts.record_id IS
    'The row of decisions.records this attempt wrote. NULL when nothing was called, or when the call was cancelled or could not be recorded.';
COMMENT ON COLUMN decisions.attempts.answerer_revision IS
    'Everything that decides an answer besides the facts and the question set: the model, its corrections and the fitted models in force. An earlier answer is used again only under the same revision.';

CREATE TABLE IF NOT EXISTS decisions.attempt_answers (
    attempt_id   uuid   NOT NULL,
    item_id      bigint NOT NULL,
    opportunity_id uuid NOT NULL,
    method       text   NOT NULL CHECK (method IN (
                              'local_model', 'learned', 'rule', 'outside_model')),
    decides      boolean NOT NULL,
    artifact_id  bigint,
    digest       text,
    answer       text,
    probability  double precision CHECK (probability BETWEEN 0 AND 1),
    shares       jsonb,
    set_aside_by text   CHECK (btrim(set_aside_by) <> ''),
    PRIMARY KEY (attempt_id, item_id, method),
    CONSTRAINT attempt_answers_set_aside_never_decides CHECK (set_aside_by IS NULL OR NOT decides),
    CONSTRAINT attempt_answers_attempt_of_the_opportunity FOREIGN KEY (attempt_id, opportunity_id)
        REFERENCES decisions.attempts (id, opportunity_id) ON DELETE RESTRICT,
    CONSTRAINT attempt_answers_item_of_the_opportunity FOREIGN KEY (item_id, opportunity_id)
        REFERENCES decisions.items (id, opportunity_id) ON DELETE RESTRICT
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_attempt_answers_one_decides
    ON decisions.attempt_answers (attempt_id, item_id) WHERE decides;

CREATE INDEX IF NOT EXISTS idx_attempt_answers_item ON decisions.attempt_answers (item_id);

COMMENT ON TABLE decisions.attempt_answers IS
    'What each method answered to each question of an attempt. The row with decides is the one the caller received; the others are there to compare.';
COMMENT ON COLUMN decisions.attempt_answers.method IS
    'local_model: mike''s own language model. learned: a model fitted on examples (artifact_id). rule: code. outside_model: Jev, until 26 December 2026.';
COMMENT ON COLUMN decisions.attempt_answers.set_aside_by IS
    'Why a fitted model''s answer did not decide. not_sure_enough: below its own limit. caller_cut_off: its measured chance is not one the caller acts on. no_cut_off_known: nobody has said from which chance the caller acts. NULL for every answer that decides and for the other methods.';
COMMENT ON COLUMN decisions.attempt_answers.answer IS
    'true or false, the option, or the score as text: the words of decisions.learning_examples.target. NULL when the method gave none.';

CREATE TABLE IF NOT EXISTS decisions.effects (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    attempt_id       uuid        NOT NULL,
    item_id          bigint,
    opportunity_id   uuid        NOT NULL,
    consumer         text        NOT NULL CHECK (btrim(consumer) <> ''),
    action           text        NOT NULL CHECK (btrim(action) <> ''),
    effective        jsonb,
    overridden_by    text        CHECK (btrim(overridden_by) <> ''),
    chance           double precision CHECK (chance BETWEEN 0 AND 1),
    position         integer     CHECK (position >= 0),
    destination      text        NOT NULL DEFAULT '',
    status           text        NOT NULL DEFAULT 'intended' CHECK (status IN (
                                     'intended', 'no_action', 'delivered', 'not_delivered')),
    receipt          text,
    failure          text,
    decided_at       timestamptz NOT NULL,
    delivered_at     timestamptz,
    deliveries       integer     NOT NULL DEFAULT 0 CHECK (deliveries >= 0),
    CONSTRAINT effects_attempt_of_the_opportunity FOREIGN KEY (attempt_id, opportunity_id)
        REFERENCES decisions.attempts (id, opportunity_id) ON DELETE RESTRICT,
    CONSTRAINT effects_item_of_the_opportunity FOREIGN KEY (item_id, opportunity_id)
        REFERENCES decisions.items (id, opportunity_id) ON DELETE RESTRICT,
    CONSTRAINT effects_one_per_destination UNIQUE NULLS NOT DISTINCT
        (attempt_id, item_id, consumer, destination),
    CONSTRAINT effects_delivered_has_a_receipt CHECK (
        status <> 'delivered' OR (receipt IS NOT NULL AND delivered_at IS NOT NULL AND deliveries > 0))
);

CREATE INDEX IF NOT EXISTS idx_effects_item ON decisions.effects (item_id) WHERE item_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_effects_destination
    ON decisions.effects (destination) WHERE destination <> '';
CREATE INDEX IF NOT EXISTS idx_effects_waiting
    ON decisions.effects (consumer, decided_at) WHERE status = 'intended';

COMMENT ON TABLE decisions.effects IS
    'What a caller did with an answer. intended is the caller''s own word. delivered needs a receipt: a row somewhere else that shows the thing arrived, or, where nothing is stored, the word of the program that used it.';
COMMENT ON COLUMN decisions.effects.opportunity_id IS
    'That of the attempt. Both keys carry it, so an effect cannot name an item of another decision.';
COMMENT ON COLUMN decisions.effects.item_id IS
    'NULL when the caller acted on a call about several items and did not say which. Such a row says nothing about any one of them.';
COMMENT ON COLUMN decisions.effects.receipt IS
    'The row that proves the delivery, such as supplied_item:812 or turn_verdict:90.';
COMMENT ON COLUMN decisions.effects.chance IS
    'The chance this action had when it was drawn. NULL when nothing was drawn.';

CREATE OR REPLACE FUNCTION decisions.fill_opportunity_of_attempt()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    SELECT t.opportunity_id INTO NEW.opportunity_id
      FROM decisions.attempts t WHERE t.id = NEW.attempt_id;
    RETURN NEW;
END $$;

DROP TRIGGER IF EXISTS trg_attempt_answers_opportunity ON decisions.attempt_answers;
CREATE TRIGGER trg_attempt_answers_opportunity BEFORE INSERT ON decisions.attempt_answers
    FOR EACH ROW WHEN (NEW.opportunity_id IS NULL)
    EXECUTE FUNCTION decisions.fill_opportunity_of_attempt();

DROP TRIGGER IF EXISTS trg_effects_opportunity ON decisions.effects;
CREATE TRIGGER trg_effects_opportunity BEFORE INSERT ON decisions.effects
    FOR EACH ROW WHEN (NEW.opportunity_id IS NULL)
    EXECUTE FUNCTION decisions.fill_opportunity_of_attempt();

CREATE TABLE IF NOT EXISTS decisions.passed_over (
    day          date   NOT NULL,
    machine_uuid uuid   NOT NULL,
    point        text   NOT NULL CHECK (point ~ '^[a-z][a-z0-9_]{1,62}$'),
    reason       text   NOT NULL CHECK (btrim(reason) <> ''),
    times        bigint NOT NULL CHECK (times > 0),
    PRIMARY KEY (day, machine_uuid, point, reason)
);

COMMENT ON TABLE decisions.passed_over IS
    'How often a caller had a case and did not ask, counted per day, where a row per case would be too many. point_off and layer_off: a caller wanted the point while it, or the whole layer, was switched off.';

CREATE TABLE IF NOT EXISTS decisions.capture_gaps (
    id           bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    machine_uuid uuid,
    point        text        NOT NULL,
    what         text        NOT NULL CHECK (what IN ('attempt', 'record_link', 'effect', 'passed_over')),
    why          text        NOT NULL,
    lost         bigint      NOT NULL CHECK (lost > 0),
    first_at     timestamptz NOT NULL,
    last_at      timestamptz NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_capture_gaps_last ON decisions.capture_gaps (last_at);

COMMENT ON TABLE decisions.capture_gaps IS
    'Rows of the tables above that were lost on their way to the database, so a count over a period with a gap is known to be short.';
