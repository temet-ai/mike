-- #718: what was later seen about one item of a decision, one row per item, question and source event.
-- decisions.outcomes holds one label per call, so two equal labels for two items of a call became one.
SET LOCAL lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS decisions.evidence (
    id             bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    point          text        NOT NULL CHECK (point ~ '^[a-z][a-z0-9_]{1,62}$'),
    axis           text        NOT NULL CHECK (btrim(axis) <> ''),
    item_key       text        NOT NULL CHECK (btrim(item_key) <> ''),
    item_id        bigint      REFERENCES decisions.items (id) ON DELETE RESTRICT,
    state          text        NOT NULL CHECK (state IN ('settled', 'excluded', 'unknown', 'censored')),
    value          text,
    writer         text        NOT NULL CHECK (writer IN (
                                   'operator', 'git', 'session', 'code', 'claude', 'jev', 'our_model',
                                   'silence', 'mixed', 'unknown')),
    source         text        NOT NULL CHECK (btrim(source) <> ''),
    source_version integer     NOT NULL CHECK (source_version > 0),
    source_key     text        NOT NULL CHECK (btrim(source_key) <> ''),
    assisted       boolean     NOT NULL DEFAULT false,
    partial        boolean     NOT NULL DEFAULT false,
    observed_at    timestamptz NOT NULL,
    available_at   timestamptz NOT NULL,
    stated_at      timestamptz NOT NULL,
    detail         jsonb       NOT NULL DEFAULT '{}'::jsonb,
    observation    integer     NOT NULL DEFAULT 1 CHECK (observation > 0),
    supersedes_id  bigint      REFERENCES decisions.evidence (id) ON DELETE RESTRICT,
    withdrawn      boolean     NOT NULL DEFAULT false,
    recorded_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT evidence_one_per_event UNIQUE
        (point, axis, item_key, source, source_key, source_version, observation),
    CONSTRAINT evidence_value_when_seen CHECK ((state IN ('settled', 'excluded')) = (value IS NOT NULL)),
    CONSTRAINT evidence_known_after_it_happened CHECK (available_at >= observed_at),
    CONSTRAINT evidence_correction_names_the_row CHECK ((observation > 1) = (supersedes_id IS NOT NULL))
);

CREATE INDEX IF NOT EXISTS idx_evidence_item ON decisions.evidence (item_id) WHERE item_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_evidence_source_recorded ON decisions.evidence (source, recorded_at);

CREATE INDEX IF NOT EXISTS idx_evidence_supersedes
    ON decisions.evidence (supersedes_id) WHERE supersedes_id IS NOT NULL;

COMMENT ON TABLE decisions.evidence IS
    'One observation about one item on one question. Rows are added and never changed: a correction is the next observation of the same event, and a withdrawn one says so. Sources that disagree are both kept.';
COMMENT ON COLUMN decisions.evidence.state IS
    'settled: value is the answer. excluded: value is an answer that was wrong, and which one was right is not known. unknown: somebody looked and it cannot be told. censored: the time to see it has not passed, or passed without anything seen. Neither of the last two is ever a no.';
COMMENT ON COLUMN decisions.evidence.available_at IS
    'From when this row may be used. For a first observation that is what its source stated. A correction, a changed time included, counts from the moment it was written, so nothing decided earlier can have known it.';
COMMENT ON COLUMN decisions.evidence.stated_at IS
    'The available_at its source stated, kept beside the one in force so the same statement is known again.';
COMMENT ON COLUMN decisions.evidence.assisted IS
    'The writer had seen a model''s answer before giving this one.';
COMMENT ON COLUMN decisions.evidence.partial IS
    'The source sees only part of the question, or only cases easier or harder than the rest.';

CREATE OR REPLACE FUNCTION decisions.keep_evidence_as_written()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.item_id IS DISTINCT FROM OLD.item_id AND OLD.item_id IS NULL
       AND to_jsonb(NEW) - 'item_id' = to_jsonb(OLD) - 'item_id' THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'decisions.evidence % is not changed; add the next observation', OLD.id;
END $$;

DROP TRIGGER IF EXISTS trg_evidence_as_written ON decisions.evidence;
CREATE TRIGGER trg_evidence_as_written BEFORE UPDATE ON decisions.evidence
    FOR EACH ROW EXECUTE FUNCTION decisions.keep_evidence_as_written();

CREATE OR REPLACE FUNCTION decisions.observe(seen jsonb)
RETURNS bigint LANGUAGE plpgsql AS $$
DECLARE
    added bigint;
BEGIN
-- Two writers of one source take turns. The insert below is a statement of its own, so it reads what
-- the writer before it committed.
PERFORM pg_advisory_xact_lock(l.key)
   FROM (SELECT DISTINCT hashtextextended('decisions.observe/' || g.point || '/' || g.source, 0) AS key
           FROM jsonb_to_recordset(seen) AS g(point text, source text)
          ORDER BY key) l;

WITH given AS (
    SELECT DISTINCT ON (g.point, g.axis, g.item_key, g.source, g.source_key, g.source_version) g.*
      FROM jsonb_to_recordset(seen) AS g(
           point text, axis text, item_key text, item_id bigint, state text, value text, writer text, source text,
           source_version integer, source_key text, assisted boolean, partial boolean,
           observed_at timestamptz, available_at timestamptz, detail jsonb, withdrawn boolean)
     ORDER BY g.point, g.axis, g.item_key, g.source, g.source_key, g.source_version,
              g.available_at DESC
),
newest AS (
    SELECT DISTINCT ON (e.point, e.axis, e.item_key, e.source, e.source_key, e.source_version) e.*
      FROM decisions.evidence e
      JOIN given g USING (point, axis, item_key, source, source_key, source_version)
     ORDER BY e.point, e.axis, e.item_key, e.source, e.source_key, e.source_version,
              e.observation DESC
),
about AS (
    SELECT DISTINCT ON (g.point, g.axis, g.item_key) g.point, g.axis, g.item_key, i.id AS item_id
      FROM given g
      JOIN decisions.items i ON i.item_key = g.item_key AND i.axis = g.axis
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = g.point
     ORDER BY g.point, g.axis, g.item_key, o.first_asked_at DESC, i.id DESC
),
written AS (
    INSERT INTO decisions.evidence
           (point, axis, item_key, item_id, state, value, writer, source, source_version, source_key,
            assisted, partial, observed_at, available_at, stated_at, detail, observation,
            supersedes_id, withdrawn)
    SELECT g.point, g.axis, g.item_key, coalesce(g.item_id, a.item_id), g.state, g.value, g.writer, g.source,
           g.source_version, g.source_key, coalesce(g.assisted, false), coalesce(g.partial, false),
           g.observed_at,
           CASE WHEN n.id IS NULL THEN g.available_at ELSE greatest(g.available_at, now()) END,
           g.available_at,
           coalesce(g.detail, '{}'::jsonb), coalesce(n.observation, 0) + 1, n.id,
           coalesce(g.withdrawn, false)
      FROM given g
      LEFT JOIN newest n USING (point, axis, item_key, source, source_key, source_version)
      LEFT JOIN about a USING (point, axis, item_key)
     WHERE (n.id IS NULL AND NOT coalesce(g.withdrawn, false))
        OR (n.id IS NOT NULL
            AND ((n.state, n.value, n.writer, n.assisted, n.partial, n.observed_at, n.stated_at,
                  n.withdrawn)
                 IS DISTINCT FROM (g.state, g.value, g.writer, coalesce(g.assisted, false),
                                   coalesce(g.partial, false), g.observed_at, g.available_at,
                                   coalesce(g.withdrawn, false))
                 OR (g.detail ? 'dialogue_digest'
                     AND n.detail -> 'dialogue_digest' IS DISTINCT FROM g.detail -> 'dialogue_digest')))
    RETURNING 1
)
SELECT count(*) INTO added FROM written;
RETURN added;
END $$;

COMMENT ON FUNCTION decisions.observe(jsonb) IS
    'Writes observations given as a JSON array and returns how many rows it added. Giving the same ones again adds nothing. A changed one becomes the next observation of its event, known from now on. So does one whose detail.dialogue_digest, the digest of the text it was read from, is another. item_id may be given where the question is not one the decision asked, such as whether a lesson was followed.';

CREATE OR REPLACE VIEW decisions.resolved_evidence AS
WITH in_force AS (
    SELECT DISTINCT ON (e.point, e.axis, e.item_key, e.source, e.source_key) e.*
      FROM decisions.evidence e
     ORDER BY e.point, e.axis, e.item_key, e.source, e.source_key,
              e.source_version DESC, e.observation DESC
),
counted AS (
    SELECT f.*, CASE f.writer WHEN 'operator' THEN 0 ELSE 1 END AS writer_rank
      FROM in_force f
     WHERE NOT f.withdrawn AND NOT f.assisted AND f.state = 'settled'
       AND f.writer IN ('operator', 'git', 'session', 'code')
),
strongest AS (
    SELECT c.*, min(c.writer_rank) OVER (PARTITION BY c.point, c.axis, c.item_key) AS best
      FROM counted c
)
SELECT s.point, s.axis, s.item_key, max(s.item_id) AS item_id,
       CASE WHEN count(DISTINCT s.value) = 1 THEN min(s.value) END AS value,
       count(DISTINCT s.value) > 1 AS conflicting,
       bool_and(s.partial) AS partial,
       min(s.available_at) AS available_at,
       array_agg(DISTINCT s.writer) AS writers,
       array_agg(DISTINCT s.source) AS sources,
       array_agg(s.id ORDER BY s.id) AS evidence_ids
  FROM strongest s
 WHERE s.writer_rank = s.best
 GROUP BY s.point, s.axis, s.item_key;

COMMENT ON VIEW decisions.resolved_evidence IS
    'What is settled about each item by the operator, git, sessions and code, without assisted and withdrawn observations. The operator counts before the others. Where equally strong sources disagree, conflicting is true and value is NULL. Whether a source may fit a model is said by decisions.learning_sources, not here.';

CREATE OR REPLACE VIEW decisions.decided_items AS
SELECT i.id AS item_id, i.opportunity_id, o.point, o.variant, i.axis, i.question_key, i.item_key,
       i.item_revision, i.position, i.target_type, i.options, i.left_out_by, i.score AS retrieval_score,
       o.subject_key,
       coalesce(i.group_key, 'session:' || i.session_id, o.group_key) AS group_key,
       coalesce(i.session_id, o.session_id) AS session_id,
       coalesce(i.operator_turn_id, o.operator_turn_id) AS operator_turn_id,
       coalesce(i.request_id, o.request_id) AS request_id, o.fleet_run_id,
       o.message_uuid, o.project_id, o.client, o.role, o.mode, o.eligibility, o.reason, o.origin AS captured,
       o.first_asked_at AS decided_at, o.known_until,
       a.id AS attempt_id, a.origin AS answer_origin, a.outcome, a.answerer, a.answerer_revision,
       a.took_ms, a.record_id, a.reused_record_id,
       a.method, a.artifact_id, a.answer, a.probability,
       e.consumer, e.action, e.effective, e.overridden_by, e.chance, e.destination, e.status,
       e.receipt, e.delivered_at,
       n.features,
       coalesce(n.state, nullif(r.state, '{}'::jsonb)) AS state,
       coalesce(r.questions -> i.question_key, n.questions -> i.question_key) AS question
  FROM decisions.items i
  JOIN decisions.opportunities o ON o.id = i.opportunity_id
  JOIN decisions.snapshots n ON n.opportunity_id = o.id
  LEFT JOIN LATERAL (
       SELECT t.*, w.method, w.artifact_id, w.answer, w.probability
         FROM decisions.attempts t
         LEFT JOIN decisions.attempt_answers w
                ON w.attempt_id = t.id AND w.item_id = i.id AND w.decides
        WHERE t.opportunity_id = o.id AND t.role = 'active'
        ORDER BY w.answer IS NOT NULL DESC, t.origin IN ('reused', 'kept'), t.asked_at DESC, t.id
        LIMIT 1
       ) a ON true
  LEFT JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
  LEFT JOIN LATERAL (
       SELECT x.*
         FROM decisions.effects x
         JOIN decisions.attempts y ON y.id = x.attempt_id
        WHERE x.item_id = i.id AND (y.id = a.id OR y.reused_record_id = a.record_id)
        ORDER BY x.status = 'delivered' DESC, x.status = 'no_action', y.id = a.id DESC, x.id
        LIMIT 1
       ) e ON true;

COMMENT ON VIEW decisions.decided_items IS
    'One row per item of every decision: the facts it was decided from, the answer the caller received, what it did and whether that arrived. Of the attempts in force that answered the item the newest counts, one that asked before one that read an earlier answer again. What was done with an answer read again counts for the answer it came from.';

CREATE TABLE IF NOT EXISTS decisions.capture_backfills (
    job         text        PRIMARY KEY CHECK (btrim(job) <> ''),
    before_id   bigint      NOT NULL,
    done        boolean     NOT NULL DEFAULT false,
    rows_read   bigint      NOT NULL DEFAULT 0,
    rows_added  bigint      NOT NULL DEFAULT 0,
    left_out    jsonb       NOT NULL DEFAULT '{}'::jsonb,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE decisions.capture_backfills IS
    'How far each job that fills the capture tables from older rows has come. It reads from the newest row back; before_id is where it goes on. left_out counts the rows it could not use, by reason.';
