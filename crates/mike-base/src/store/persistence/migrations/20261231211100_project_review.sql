-- mike#800: one review of a project's lessons continues from its last one. A review reads the new
-- verdicts on the lessons that project's sessions were given, and saves its assessment as a version in
-- state.actor_checkpoints, beside the assessments about a session (mike#779). Its claim and position
-- are a row of state.project_work (mike#799).
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.project_work
    DROP CONSTRAINT project_work_purpose_check,
    ADD CONSTRAINT project_work_purpose_check
        CHECK (purpose IN ('raw_to_daily', 'daily_to_long_term', 'memory_review')),
    ADD COLUMN read_judged_at timestamptz,
    ADD COLUMN read_item_id bigint,
    ADD CONSTRAINT project_work_position CHECK ((read_judged_at IS NULL) = (read_item_id IS NULL));
COMMENT ON COLUMN state.project_work.read_judged_at IS
    'With read_item_id, the position of a memory review: judged_at and supplied_item_id of the last verdict it has read. Null for the other purposes.';

ALTER TABLE state.actor_checkpoints
    ALTER COLUMN work_id DROP NOT NULL,
    ALTER COLUMN through_request_id DROP NOT NULL,
    ALTER COLUMN through_ord DROP NOT NULL,
    ADD COLUMN project_work_id bigint REFERENCES state.project_work(id) ON DELETE CASCADE,
    ADD CONSTRAINT actor_checkpoints_owner CHECK ((work_id IS NULL) <> (project_work_id IS NULL)),
    ADD CONSTRAINT actor_checkpoints_session_place
        CHECK (work_id IS NULL OR (through_request_id IS NOT NULL AND through_ord IS NOT NULL)),
    ADD CONSTRAINT actor_checkpoints_project_version UNIQUE (project_work_id, version);
CREATE INDEX actor_checkpoints_project_created ON state.actor_checkpoints (created_at, id)
    WHERE project_work_id IS NOT NULL;
COMMENT ON COLUMN state.actor_checkpoints.project_work_id IS
    'The project work this is a version of: a review of the project''s lessons. Exactly one of this and work_id is set.';
COMMENT ON COLUMN state.actor_checkpoints.read_calls IS
    'What this version read: tool call ids for a session, supplied item ids for a project review.';

CREATE TABLE state.project_review_questions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_work_id bigint NOT NULL REFERENCES state.project_work(id) ON DELETE CASCADE,
    source_work_id bigint REFERENCES state.project_work(id) ON DELETE CASCADE,
    lesson_id bigint NOT NULL REFERENCES memory.lessons(id) ON DELETE CASCADE,
    lesson_revision int NOT NULL,
    question text NOT NULL CHECK (char_length(question) <= 220),
    waits_for text NOT NULL CHECK (char_length(waits_for) <= 100),
    evidence bigint[] NOT NULL DEFAULT '{}' CHECK (cardinality(evidence) <= 10),
    opened_by bigint REFERENCES state.actor_checkpoints(id) ON DELETE SET NULL,
    last_shown_by bigint REFERENCES state.actor_checkpoints(id) ON DELETE SET NULL,
    closed_by bigint REFERENCES state.actor_checkpoints(id) ON DELETE SET NULL,
    closed_reason text,
    closed_evidence bigint[] NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (closed_by IS NULL OR closed_reason IS NOT NULL)
);
CREATE INDEX project_review_questions_open ON state.project_review_questions (project_work_id)
    WHERE closed_by IS NULL AND closed_reason IS NULL;
CREATE INDEX project_review_questions_work ON state.project_review_questions (project_work_id);
CREATE INDEX project_review_questions_source ON state.project_review_questions (source_work_id)
    WHERE source_work_id IS NOT NULL;
CREATE INDEX project_review_questions_lesson ON state.project_review_questions (lesson_id);
CREATE INDEX project_review_questions_opened ON state.project_review_questions (opened_by)
    WHERE opened_by IS NOT NULL;
CREATE INDEX project_review_questions_shown ON state.project_review_questions (last_shown_by)
    WHERE last_shown_by IS NOT NULL;
CREATE INDEX project_review_questions_closed ON state.project_review_questions (closed_by)
    WHERE closed_by IS NOT NULL;
COMMENT ON TABLE state.project_review_questions IS
    'mike#800: what a review of a project''s lessons could not settle, and what would settle it. Open while closed_reason is null; asked again in turn until then.';
COMMENT ON COLUMN state.project_review_questions.source_work_id IS
    'The project the question was opened in, when that one was merged into this one.';

CREATE TABLE state.project_review_carries (
    checkpoint_id bigint PRIMARY KEY REFERENCES state.actor_checkpoints(id) ON DELETE CASCADE,
    project_work_id bigint NOT NULL REFERENCES state.project_work(id) ON DELETE CASCADE,
    accepted_by bigint REFERENCES state.actor_checkpoints(id) ON DELETE CASCADE
);
CREATE INDEX project_review_carries_work ON state.project_review_carries (project_work_id);
CREATE INDEX project_review_carries_accepted ON state.project_review_carries (accepted_by)
    WHERE accepted_by IS NOT NULL;
COMMENT ON TABLE state.project_review_carries IS
    'mike#800: the last review of a merged project, which the surviving project''s next review still has to read. accepted_by is the review that read it.';

CREATE TABLE state.project_review_exceptions (
    project_work_id bigint NOT NULL REFERENCES state.project_work(id) ON DELETE CASCADE,
    supplied_item_id bigint NOT NULL REFERENCES memory.supplied_items(id) ON DELETE CASCADE,
    judged_at timestamptz NOT NULL,
    unread boolean NOT NULL,
    PRIMARY KEY (project_work_id, supplied_item_id)
);
CREATE INDEX project_review_exceptions_item ON state.project_review_exceptions (supplied_item_id);
COMMENT ON TABLE state.project_review_exceptions IS
    'mike#800: verdicts of a merged project that lie on the wrong side of the surviving project''s position: unread ones behind it, read ones ahead of it. A row applies while the verdict keeps that judged_at.';

-- The only definition of which verdicts a project's review has still to read. A verdict is left out for
-- five minutes, so that one whose transaction is still open is not passed over. A project without a
-- review row counts as having read up to 24 hours ago.
CREATE VIEW state.project_verdicts_waiting AS
SELECT s.project_id, v.supplied_item_id, v.judged_at, i.lesson_id, i.session_id,
       coalesce(v.hand_verdict, v.verdict) AS verdict, v.rationale
  FROM memory.supplied_item_verdicts v
  JOIN memory.supplied_items i ON i.id = v.supplied_item_id AND i.lesson_id IS NOT NULL
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN projects.projects p ON p.id = s.project_id AND p.merged_into_id IS NULL
                          AND p.id IS DISTINCT FROM projects.sentinel_id()
  LEFT JOIN state.project_work w ON w.project_id = s.project_id AND w.purpose = 'memory_review'
  LEFT JOIN state.project_review_exceptions e
         ON e.project_work_id = w.id AND e.supplied_item_id = v.supplied_item_id
        AND e.judged_at = v.judged_at
 WHERE v.judged_at < now() - interval '5 minutes'
   AND coalesce(e.unread,
                (v.judged_at, v.supplied_item_id)
                > (coalesce(w.read_judged_at, now() - interval '24 hours'), coalesce(w.read_item_id, 0)));
COMMENT ON VIEW state.project_verdicts_waiting IS
    'mike#800: each verdict on a lesson given to a session of the project that the project''s review has not read.';

ALTER TABLE memory.lesson_maintenance_refusals
    DROP CONSTRAINT IF EXISTS lesson_maintenance_refusals_pass_check;
ALTER TABLE memory.lesson_maintenance_refusals
    ADD CONSTRAINT lesson_maintenance_refusals_pass_check
        CHECK (pass IN ('shape', 'placement', 'audience', 'project_review'));
