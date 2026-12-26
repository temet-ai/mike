-- #718: what a session did with a lesson, card or topic that mike gave it, read from its own tool
-- calls. No model has a part in it, so it can teach lesson selection and check the supply verdicts.
SET LOCAL lock_timeout = '2s';

CREATE TABLE decisions.lesson_receipt_sources (
    source text PRIMARY KEY CHECK (source ~ '^[a-z][a-z0-9_]*_v[0-9]+$'),
    observes text NOT NULL,
    installed_at timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE decisions.lesson_receipt_sources IS
    'The extractors that may write a lesson receipt. A changed rule is a new source with a new version. installed_at parts the first pass over history from live receipts, see lesson_receipts.available_at.';

INSERT INTO decisions.lesson_receipt_sources (source, observes) VALUES
    ('lesson_action_v1', 'A tool call of the main session, after the request that carried the lesson, that runs a command or tool the lesson tells it to use (used) or never to use (ignored).'),
    ('lesson_moment_v1', 'The moment a lesson is about, such as a push, a tool or a repository, came up neither in the prompt nor in any tool call until the operator''s next message (not_applicable), or a call was that very moment (it applied; whether it was followed is not known).'),
    ('card_thread_v1', 'A call of the main session on the card''s own thread after the card arrived: a write is use, a read is access.'),
    ('topic_recall_v1', 'The lessons of the topic were recalled in the next turn: access.');

CREATE TABLE decisions.lesson_receipts (
    supplied_item_id bigint PRIMARY KEY REFERENCES memory.supplied_items (id) ON DELETE CASCADE,
    revision integer NOT NULL CHECK (revision > 0),
    verdict text CHECK (verdict IN ('used', 'ignored', 'not_applicable')),
    unsettled text CHECK (unsettled IN ('not_exposed', 'no_capture', 'no_checkable_action',
        'already_doing', 'told_by_prompt', 'conflict', 'opportunity_unclear',
        'adherence_unknown', 'accessed_only')),
    available_at timestamptz NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT now(),
    writer text NOT NULL CHECK (writer IN ('operator', 'git', 'session', 'code')),
    source text NOT NULL REFERENCES decisions.lesson_receipt_sources (source),
    source_key text NOT NULL,
    exposed_at timestamptz,
    applicable boolean,
    both_ways boolean,
    followed boolean,
    before_supply boolean,
    accessed boolean,
    action_failed boolean,
    evidence jsonb NOT NULL DEFAULT '{}'::jsonb,
    checked_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT lesson_receipts_settled_or_not CHECK ((verdict IS NULL) = (unsettled IS NOT NULL)),
    CONSTRAINT lesson_receipts_verdict_needs_exposure CHECK (verdict IS NULL OR exposed_at IS NOT NULL),
    CONSTRAINT lesson_receipts_no_credit_for_earlier_work
        CHECK (verdict IS DISTINCT FROM 'used' OR before_supply IS NOT TRUE)
);

CREATE INDEX idx_lesson_receipts_settled ON decisions.lesson_receipts (available_at)
    INCLUDE (supplied_item_id, verdict) WHERE verdict IS NOT NULL;
CREATE INDEX idx_lesson_receipts_source ON decisions.lesson_receipts (source, checked_at);

COMMENT ON TABLE decisions.lesson_receipts IS
    'The receipt in force for each supplied item, settled or not. A NULL verdict is a mask, never a no; unsettled says what is missing. Read decisions.lesson_receipt_log for anything as of an earlier time.';
COMMENT ON COLUMN decisions.lesson_receipts.available_at IS
    'When the receipt could first be used. Live: when it was written. The first receipt of an item whose window had closed before its source was installed: that close plus the 30 minutes the sweep waits. A later revision: when it was written.';
COMMENT ON COLUMN decisions.lesson_receipts.exposed_at IS
    'When the first request that carried the item and got an answer was sent. NULL: no such request, so the session never saw it.';
COMMENT ON COLUMN decisions.lesson_receipts.both_ways IS
    'This lesson''s text lets code see that it applied and also that it did not. false: only one of the two could ever show, so applicable says more about the text than about the session, and must not teach whether a lesson applies. NULL for cards and topics.';
COMMENT ON COLUMN decisions.lesson_receipts.before_supply IS
    'The session had already done it before the item arrived, so the item is not credited.';
COMMENT ON COLUMN decisions.lesson_receipts.action_failed IS
    'The result of the matched call. A check that failed was still run.';

CREATE TABLE decisions.lesson_receipt_log (
    supplied_item_id bigint NOT NULL REFERENCES memory.supplied_items (id) ON DELETE CASCADE,
    revision integer NOT NULL,
    verdict text,
    unsettled text,
    available_at timestamptz NOT NULL,
    recorded_at timestamptz NOT NULL,
    superseded_at timestamptz,
    writer text NOT NULL,
    source text NOT NULL,
    source_key text NOT NULL,
    exposed_at timestamptz,
    applicable boolean,
    both_ways boolean,
    followed boolean,
    before_supply boolean,
    accessed boolean,
    action_failed boolean,
    evidence jsonb NOT NULL,
    PRIMARY KEY (supplied_item_id, revision),
    CONSTRAINT lesson_receipt_log_in_time_order CHECK (superseded_at >= available_at)
);

CREATE UNIQUE INDEX uq_lesson_receipt_log_in_force
    ON decisions.lesson_receipt_log (supplied_item_id) WHERE superseded_at IS NULL;

COMMENT ON TABLE decisions.lesson_receipt_log IS
    'Every revision of every lesson receipt. As of time t: verdict IS NOT NULL AND available_at <= t AND (superseded_at IS NULL OR superseded_at > t), at most one row per item. Add recorded_at <= the time of a replay''s manifest to pin it.';

-- A receipt changes only by its next revision, and never becomes available before the one it
-- replaces. So the log holds one receipt per item at any time.
CREATE FUNCTION decisions.revise_lesson_receipt() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.revision = OLD.revision THEN
        IF to_jsonb(NEW) - 'checked_at' IS DISTINCT FROM to_jsonb(OLD) - 'checked_at' THEN
            RAISE EXCEPTION 'receipt of supplied item % changed without a new revision', OLD.supplied_item_id
                USING ERRCODE = 'check_violation';
        END IF;
    ELSIF NEW.supplied_item_id <> OLD.supplied_item_id OR NEW.revision <> OLD.revision + 1
          OR NEW.available_at < OLD.available_at OR NEW.recorded_at < OLD.recorded_at THEN
        RAISE EXCEPTION 'revision % of the receipt of supplied item % does not follow revision %',
            NEW.revision, OLD.supplied_item_id, OLD.revision
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER lesson_receipt_in_order BEFORE UPDATE ON decisions.lesson_receipts
    FOR EACH ROW EXECUTE FUNCTION decisions.revise_lesson_receipt();

CREATE FUNCTION decisions.log_lesson_receipt() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE decisions.lesson_receipt_log SET superseded_at = NEW.available_at
     WHERE supplied_item_id = NEW.supplied_item_id AND superseded_at IS NULL;
    INSERT INTO decisions.lesson_receipt_log
           (supplied_item_id, revision, verdict, unsettled, available_at, recorded_at, writer, source,
            source_key, exposed_at, applicable, both_ways, followed, before_supply, accessed, action_failed,
            evidence)
    VALUES (NEW.supplied_item_id, NEW.revision, NEW.verdict, NEW.unsettled, NEW.available_at,
            NEW.recorded_at, NEW.writer, NEW.source, NEW.source_key, NEW.exposed_at, NEW.applicable,
            NEW.both_ways,
            NEW.followed, NEW.before_supply, NEW.accessed, NEW.action_failed,
            NEW.evidence);
    RETURN NULL;
END
$$;

CREATE TRIGGER lesson_receipt_first AFTER INSERT ON decisions.lesson_receipts
    FOR EACH ROW EXECUTE FUNCTION decisions.log_lesson_receipt();
CREATE TRIGGER lesson_receipt_revised AFTER UPDATE ON decisions.lesson_receipts
    FOR EACH ROW WHEN (old.revision IS DISTINCT FROM new.revision)
    EXECUTE FUNCTION decisions.log_lesson_receipt();

-- A supply verdict taken from a receipt is the session's own act. A check by hand has no proven writer.
CREATE OR REPLACE FUNCTION decisions.verdict_writer(model text, by_hand boolean)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN by_hand THEN 'unknown'
        WHEN model LIKE 'typesafe/%' THEN 'jev'
        WHEN model LIKE 'local/%' THEN 'our_model'
        WHEN model LIKE 'claude%' THEN 'claude'
        WHEN model IN ('card_thread_call', 'recall_tag') THEN 'code'
        WHEN model = 'lesson_receipt' THEN 'session'
        ELSE 'unknown'
    END
$$;

COMMENT ON FUNCTION decisions.verdict_writer(text, boolean) IS
    'Who wrote a supply verdict, from the model on the row. unknown for a check by hand: hand_checked_by is free text, and nothing proves who wrote it. local/... is mike''s own model. card_thread_call and recall_tag are verdicts that mike''s code gave from what the session did. lesson_receipt is a verdict taken from decisions.lesson_receipts, the session''s own tool calls.';

-- What came of a supply when no model has a say. hand_checked_by is free text and nothing proves who
-- wrote it, so a check by hand gives no verdict here. One that says otherwise takes the receipt out.
CREATE VIEW decisions.independent_supply_verdicts AS
SELECT g.supplied_item_id, g.verdict, g.writer, g.available_at
  FROM decisions.lesson_receipts g
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = g.supplied_item_id
 WHERE g.verdict IS NOT NULL
   AND (v.hand_verdict IS NULL
        OR g.verdict = CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                                           WHEN 'corrected_anyway' THEN 'ignored'
                                           ELSE v.hand_verdict END);

COMMENT ON VIEW decisions.independent_supply_verdicts IS
    'The supplies that a receipt settled, one row each: no model''s verdict and no check by hand. A receipt that a check by hand contradicts is left out. A supply that is not here is not known; it is not a no.';

-- A lesson that mike holds back can be drawn to go out anyway. One row for each hold that could have
-- been drawn, sent or not, so a delivery that failed stays in the group it was drawn into.
CREATE TABLE decisions.lesson_draws (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    attempt_id uuid,
    lesson_id bigint NOT NULL REFERENCES memory.lessons (id) ON DELETE CASCADE,
    session_id bigint NOT NULL REFERENCES sessions.sessions (id) ON DELETE CASCADE,
    record_id bigint REFERENCES decisions.records (id) ON DELETE SET NULL,
    lesson_revision integer,
    context_id bigint,
    stage text NOT NULL CHECK (stage IN ('model', 'learned', 'match', 'legacy')),
    chance double precision NOT NULL CHECK (chance > 0 AND chance < 1),
    drawn boolean NOT NULL,
    drawn_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT lesson_draws_once_per_attempt UNIQUE (attempt_id, lesson_id),
    CONSTRAINT lesson_draws_assignment_known CHECK ((attempt_id IS NULL) = (stage = 'legacy'))
);

CREATE INDEX idx_lesson_draws_lesson ON decisions.lesson_draws (lesson_id);
CREATE INDEX idx_lesson_draws_session ON decisions.lesson_draws (session_id);
CREATE INDEX idx_lesson_draws_record ON decisions.lesson_draws (record_id) WHERE record_id IS NOT NULL;
CREATE INDEX idx_lesson_draws_drawn_at ON decisions.lesson_draws (drawn_at);

COMMENT ON TABLE decisions.lesson_draws IS
    'One row per held lesson that the let-through draw could send: drawn is true when it did. attempt_id is the decision that drew. The supply it became is the memory.supplied_items row with that decision_attempt, lesson and chance, and nothing else links the two. stage is where the lesson was held: by the model, by the learned selection or by the match floor. legacy: drawn before supplies carried the attempt, so what came of it is not known.';

DROP VIEW decisions.let_through_lessons;
CREATE VIEW decisions.let_through_lessons AS
SELECT d.id AS draw_id, d.attempt_id, d.session_id, d.lesson_id, d.stage, d.drawn_at, d.chance,
       i.id AS supplied_item_id, i.supplied_at, got.exposed_at, judged.verdict,
       judged.verdict <> 'used' AS hold_was_right, judged.writer, got.unsettled
  FROM decisions.lesson_draws d
  LEFT JOIN LATERAL (
       SELECT s.id, s.supplied_at
         FROM memory.supplied_items s
        WHERE s.decision_attempt = d.attempt_id AND s.lesson_id = d.lesson_id
          AND s.session_id = d.session_id AND s.chance = d.chance
        ORDER BY s.supplied_at, s.id
        LIMIT 1) i ON true
  LEFT JOIN decisions.lesson_receipts got ON got.supplied_item_id = i.id
  LEFT JOIN decisions.independent_supply_verdicts known ON known.supplied_item_id = i.id
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  LEFT JOIN LATERAL (
       SELECT coalesce(v.hand_verdict, known.verdict, v.verdict) AS verdict,
              CASE WHEN v.hand_verdict IS NULL AND known.supplied_item_id IS NOT NULL THEN known.writer
                   ELSE decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL) END AS writer
        WHERE known.supplied_item_id IS NOT NULL OR v.supplied_item_id IS NOT NULL
       ) judged ON true
 WHERE d.drawn;

COMMENT ON VIEW decisions.let_through_lessons IS
    'The held lessons that a draw sent, with what came of each. supplied_item_id is NULL when it never reached a request, and for every legacy draw. Holding one was right when the session did not use it. verdict, hold_was_right and writer come from a check by hand, else the session''s receipt, else the supply verdict of a model, and are NULL until one is there. The writer of a check by hand is unknown, so it is shown and no rate counts it.';
