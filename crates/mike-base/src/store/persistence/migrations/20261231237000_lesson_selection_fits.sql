-- #717: which lessons a prompt gets is decided by a model fitted on what sessions did with earlier
-- lessons, read from decisions.lesson_receipt_log. Until now the fit, the record of each lesson and its
-- situations came from verdicts that models had written.
--
-- New tables, so that a mike of an earlier build cannot write such verdicts into them:
-- memory.lesson_use_calibrations and memory.lesson_situations stay for those builds and for history.

SET LOCAL lock_timeout = '2s';

CREATE TABLE memory.lesson_selection_fits (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    fitted_at        timestamptz NOT NULL DEFAULT now(),
    known_at         timestamptz NOT NULL,
    feature_version  integer     NOT NULL CHECK (feature_version > 0),
    manifest         text        NOT NULL CHECK (manifest ~ '^[0-9a-f]{64}$'),
    decision         text        NOT NULL
        CHECK (decision IN ('activated', 'kept_what_runs', 'took_back', 'too_little')),
    reason           text        NOT NULL CHECK (btrim(reason) <> ''),
    compared_with_id bigint      REFERENCES memory.lesson_selection_fits (id) ON DELETE RESTRICT,
    model            jsonb,
    report           jsonb       NOT NULL,
    taken_back_at    timestamptz,
    taken_back_why   text,
    CONSTRAINT lesson_selection_fits_model_unless_too_little
        CHECK ((model IS NULL) = (decision = 'too_little')),
    CONSTRAINT lesson_selection_fits_taken_back_with_a_reason
        CHECK ((taken_back_at IS NULL) = (taken_back_why IS NULL)),
    CONSTRAINT lesson_selection_fits_only_an_active_one_is_taken_back
        CHECK (taken_back_at IS NULL OR decision = 'activated')
);

CREATE INDEX idx_lesson_selection_fits_in_force
    ON memory.lesson_selection_fits (feature_version, id DESC)
    WHERE decision = 'activated' AND taken_back_at IS NULL;

COMMENT ON TABLE memory.lesson_selection_fits IS
    'One row per fit of the model that chooses lessons, those that lost included. In force: the newest activated row of the running feature version that was not taken back. With none, the local model decides as before. A fit decides only where report shows it proven: warm and cold (6 or more judged sessions, or fewer), hold and keep, each apart.';
COMMENT ON COLUMN memory.lesson_selection_fits.known_at IS
    'The newest receipt the fit could read. The same known_at reads the same evidence again.';
COMMENT ON COLUMN memory.lesson_selection_fits.manifest IS
    'SHA-256 over every example of the fit with its inputs, target, chance and receipt revision. The same manifest is the same fit, so it is not fitted twice.';
COMMENT ON COLUMN memory.lesson_selection_fits.report IS
    'Counts, dates and sessions of the three parts, what was left out, the proof of each cut, every method compared on the test week, and how the fit in force did there.';

CREATE TABLE memory.lesson_receipt_records (
    lesson_id       bigint      PRIMARY KEY REFERENCES memory.lessons (id) ON DELETE CASCADE,
    judged          integer     NOT NULL CHECK (judged >= 0),
    applicable      integer     NOT NULL CHECK (applicable BETWEEN 0 AND judged),
    told            integer     NOT NULL CHECK (told >= 0),
    used            integer     NOT NULL CHECK (used BETWEEN 0 AND told),
    embedding_model text        NOT NULL,
    applied_mean    vector(768),
    applied_n       integer     NOT NULL,
    beside_mean     vector(768),
    beside_n        integer     NOT NULL,
    known_at        timestamptz NOT NULL,
    CONSTRAINT lesson_receipt_records_say_something CHECK (judged + told > 0),
    CONSTRAINT lesson_receipt_records_applied_mean_with_count
        CHECK (applied_n >= 0 AND (applied_mean IS NULL) = (applied_n = 0)),
    CONSTRAINT lesson_receipt_records_beside_mean_with_count
        CHECK (beside_n >= 0 AND (beside_mean IS NULL) = (beside_n = 0))
);

COMMENT ON TABLE memory.lesson_receipt_records IS
    'What sessions did with each lesson that a prompt was given, from decisions.lesson_receipt_log alone. Each count is of sessions, each once: judged (a receipt that could have said either shows whether the lesson applied), applicable (it did), told (it is known whether it was followed) and used. The means are the session states where it applied and where it did not; a state is the mean of the supply turn''s prompt vector and the three before it. A lesson that a project review rewrote has the older text''s record too. Lessons in the rules file and session families kept back for evaluation are left out. Rebuilt whole when a newer receipt is there; lesson selection reads it.';

CREATE OR REPLACE VIEW state.lesson_situation_reach AS
WITH supplied AS (
    SELECT lesson_id, count(*) AS supplied
      FROM memory.supplied_items
     WHERE item_kind = 'lesson'
     GROUP BY lesson_id
),
situations AS (
    SELECT s.lesson_id, s.applied_n AS used_n, s.beside_n AS not_used_n,
           1 - (s.applied_mean <=> s.beside_mean) AS separation
      FROM memory.lesson_receipt_records s
      JOIN memory.semantic_embedders e ON e.status = 'current' AND e.model = s.embedding_model
)
SELECT l.id AS lesson_id,
       coalesce(i.supplied, 0) AS supplied,
       coalesce(s.used_n, 0) AS used_n,
       coalesce(s.not_used_n, 0) AS not_used_n,
       s.separation,
       CASE WHEN i.supplied IS NULL THEN 'never_supplied'
            WHEN s.used_n = 0 AND s.not_used_n >= 20 THEN 'never_used'
            WHEN s.used_n + s.not_used_n >= 6 AND s.separation >= 0.99 THEN 'indistinct'
            ELSE 'placed'
       END AS reach
  FROM memory.lessons l
  JOIN memory.lesson_stages ls ON ls.id = l.stage_id
  JOIN memory.lesson_sources src ON src.id = l.source_id
  LEFT JOIN memory.lesson_routes r ON r.lesson_id = l.id
  LEFT JOIN supplied i ON i.lesson_id = l.id
  LEFT JOIN situations s ON s.lesson_id = l.id
 WHERE l.archived_at IS NULL
   AND l.retired_at IS NULL
   AND (l.expires_at IS NULL OR l.expires_at > now())
   AND (ls.code IN ('daily', 'long_term') OR (ls.code = 'raw' AND src.code = 'operator'))
   AND coalesce(r.route, 'injection') = 'injection';

COMMENT ON VIEW state.lesson_situation_reach IS
    'One row per active lesson delivered by injection: how often it was supplied, the supplies where it applied (used_n) and where it did not (not_used_n) by the sessions'' own receipts, on the embedding model of record, and reach. never_supplied: no supply yet. never_used: 20 or more settled supplies and it never applied, so the situation rule holds it back. indistinct: six or more, and the two means point the same way (separation, their cosine, at least 0.99), so the rule cannot tell them apart. placed: everything else, lessons with too little history included. Read by the memory review brief.';
COMMENT ON TABLE memory.lesson_situations IS
    'Written and read only by a mike older than migration 20261231237000. Its means come from verdicts that models wrote. memory.lesson_receipt_records took its place.';
COMMENT ON TABLE memory.lesson_use_calibrations IS
    'Written and read only by a mike older than migration 20261231237000. Its weights were fitted on verdicts that models wrote. memory.lesson_selection_fits took its place.';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason)
VALUES ('lesson_supply', '*', 'lesson_receipt', 1, 'session', 'fit',
        'What the session did after a lesson was in its prompt, read from its own tool calls in decisions.lesson_receipt_log. It never reads what mike or a model answered about the lesson.',
        'A receipt says whether the lesson came up and whether it was followed. Lessons that mike held are seen only where a draw sent them, with the chance on record.'),
       ('lesson_supply', '*', 'operator_check', 1, 'operator', 'review',
        'A verdict on a supplied lesson that was set by hand after the session (memory.supplied_item_verdicts.hand_verdict).',
        'hand_checked_by is free text, so nothing proves who set it. It trains nothing and is in no input. A receipt that it denies is left out from the time of the check.')
ON CONFLICT (point, axis, source) DO NOTHING;
