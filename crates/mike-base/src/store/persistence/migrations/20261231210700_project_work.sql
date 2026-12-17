-- mike#799: the progress of one project's lesson consolidation. One machine claims a project for one
-- purpose, and the work that waits is read from the lessons themselves, so a merged project's lessons
-- take their work with them.
SET LOCAL lock_timeout = '2s';

CREATE TABLE state.project_work (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id bigint NOT NULL REFERENCES projects.projects(id) ON DELETE CASCADE,
    purpose text NOT NULL CHECK (purpose IN ('raw_to_daily', 'daily_to_long_term')),
    due_at timestamptz NOT NULL DEFAULT now(),
    attempts int NOT NULL DEFAULT 0,
    waits int NOT NULL DEFAULT 0,
    refused jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(refused) = 'array'),
    unanswered jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(unanswered) = 'array'),
    last_error text,
    last_result text,
    last_completed_at timestamptz,
    machine_uuid uuid REFERENCES projects.machines(machine_uuid) ON DELETE SET NULL,
    boot_id bigint REFERENCES state.boots(id) ON DELETE SET NULL,
    fence bigint NOT NULL DEFAULT 0,
    expires_at timestamptz,
    closed_at timestamptz,
    closed_reason text,
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, purpose),
    CHECK ((closed_at IS NULL) = (closed_reason IS NULL))
);
CREATE INDEX project_work_machine ON state.project_work (machine_uuid) WHERE machine_uuid IS NOT NULL;
CREATE INDEX project_work_boot ON state.project_work (boot_id) WHERE boot_id IS NOT NULL;

COMMENT ON TABLE state.project_work IS
    'mike#799: one project''s consolidation for one purpose: the claim, when it is due, its attempts and its last result. The lessons that wait are in state.project_lessons_waiting.';
COMMENT ON COLUMN state.project_work.attempts IS
    'Database failures in a row. An embedder that does not answer counts in waits.';
COMMENT ON COLUMN state.project_work.refused IS
    'Lessons the embedder refused: lesson_id, revision, attempts, retry_at, error. After eight attempts retry_at is null and the lesson is held until its revision changes.';
COMMENT ON COLUMN state.project_work.unanswered IS
    'Lessons whose embedding call got no usable answer: lesson_id, tried_at, error. They are asked after all others, the one tried longest ago first.';

-- The only definition of which lessons wait for which step. Stage 1 is raw and stage 2 is daily, as in
-- the partial indexes of memory.lessons. refused_until is infinity while a lesson is held.
CREATE VIEW state.project_lessons_waiting AS
WITH waiting AS (
    SELECT 'raw_to_daily' AS purpose, l.project_id, l.id AS lesson_id, l.revision,
           l.created_at AS since
      FROM memory.lessons l
     WHERE l.stage_id = 1 AND l.embedded_at IS NULL
       AND l.source_id NOT IN (SELECT s.id FROM memory.lesson_sources s WHERE s.code = 'carry')
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_shape_findings f
                        WHERE f.lesson_id = l.id AND f.resolution IS NULL)
    UNION ALL
    SELECT 'daily_to_long_term', l.project_id, l.id, l.revision, coalesce(l.embedded_at, l.created_at)
      FROM memory.lessons l
     WHERE l.stage_id = 2 AND l.archived_at IS NULL
)
SELECT q.purpose, q.project_id, q.lesson_id, q.revision, q.since,
       CASE WHEN r.lesson_id IS NOT NULL THEN coalesce(r.retry_at, 'infinity') END AS refused_until,
       u.tried_at
  FROM waiting q
  JOIN projects.projects p ON p.id = q.project_id AND p.merged_into_id IS NULL
  LEFT JOIN state.project_work w ON w.project_id = q.project_id AND w.purpose = q.purpose
  LEFT JOIN LATERAL jsonb_to_recordset(w.refused)
            AS r(lesson_id bigint, revision int, retry_at timestamptz)
         ON r.lesson_id = q.lesson_id AND r.revision = q.revision
  LEFT JOIN LATERAL jsonb_to_recordset(w.unanswered) AS u(lesson_id bigint, tried_at timestamptz)
         ON u.lesson_id = q.lesson_id;

COMMENT ON VIEW state.project_lessons_waiting IS
    'mike#799: each lesson that waits to move to daily or to long-term, since when, and until when a refusal holds it back.';

-- Installation upkeep has one run for each nightly cutoff. The run writes no actions.
INSERT INTO memory.consolidation_run_kinds (id, code) OVERRIDING SYSTEM VALUE
VALUES (4, 'upkeep') ON CONFLICT (id) DO NOTHING;
SELECT setval('memory.consolidation_run_kinds_id_seq', 4);

ALTER TABLE memory.consolidation_runs
    ADD COLUMN cutoff timestamptz,
    ADD CONSTRAINT consolidation_runs_cutoff_is_upkeep CHECK ((cutoff IS NOT NULL) = (run_kind_id = 4));
CREATE UNIQUE INDEX consolidation_runs_cutoff ON memory.consolidation_runs (cutoff);

COMMENT ON COLUMN memory.consolidation_runs.cutoff IS
    'The nightly hour an upkeep run belongs to. Unique, so that hour has one run however many machines try. NULL for every other kind.';

-- A lesson held after eight refusals is tried again once its text changes, and a text edit changed none
-- of the columns that wake the lesson workers.
CREATE OR REPLACE TRIGGER trg_lessons_row_changed_update
AFTER UPDATE ON memory.lessons
FOR EACH ROW WHEN (OLD.stage_id IS DISTINCT FROM NEW.stage_id
                   OR OLD.embedded_at IS DISTINCT FROM NEW.embedded_at
                   OR OLD.project_id IS DISTINCT FROM NEW.project_id
                   OR OLD.source_id IS DISTINCT FROM NEW.source_id
                   OR OLD.revision IS DISTINCT FROM NEW.revision)
EXECUTE FUNCTION mike.notify_row_changed_lessons();
