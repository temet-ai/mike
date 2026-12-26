-- A method that a session proved can be kept as a worked example: a lesson with source
-- 'worked_example' and topic 'technique:<slug>'. One example stays raw, where only a search finds it.
-- A second, independent session that proves the same method makes it daily.
SET LOCAL lock_timeout = '5s';

INSERT INTO memory.lesson_sources (code) VALUES ('worked_example') ON CONFLICT (code) DO NOTHING;

ALTER TABLE memory.lesson_proposal_jobs
    ADD COLUMN worked_turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE CASCADE,
    ADD COLUMN worked_kind text,
    ADD CONSTRAINT lesson_proposal_jobs_worked_key UNIQUE (worked_turn_id, worked_kind),
    ADD CONSTRAINT lesson_proposal_jobs_worked_check
        CHECK ((worked_turn_id IS NULL) = (worked_kind IS NULL)),
    DROP CONSTRAINT lesson_proposal_jobs_source_check,
    ADD CONSTRAINT lesson_proposal_jobs_source_check
        CHECK (num_nonnulls(verdict_id, interjection_id, finish_check_turn_id, worked_turn_id) = 1);

COMMENT ON COLUMN memory.lesson_proposal_jobs.worked_turn_id IS
    'The turn in which a session proved a method. candidate holds where it was found and proposed the example drafted from it.';
COMMENT ON COLUMN memory.lesson_proposal_jobs.worked_kind IS
    'What the learning audit found in that turn. With worked_turn_id it names one find, which is drafted once.';

ALTER TABLE memory.lesson_proposal_evidence
    ADD COLUMN worked_turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE CASCADE,
    ADD COLUMN worked_kind text,
    ADD COLUMN worked_request_ids bigint[],
    ADD COLUMN worked_independent boolean,
    ADD CONSTRAINT lesson_proposal_evidence_worked_key UNIQUE (worked_turn_id, worked_kind),
    ADD CONSTRAINT lesson_proposal_evidence_worked_check
        CHECK (num_nonnulls(worked_turn_id, worked_kind, worked_independent) IN (0, 3)
               AND (worked_turn_id IS NULL) = (worked_request_ids IS NULL)
               AND cardinality(worked_request_ids) > 0),
    DROP CONSTRAINT lesson_proposal_evidence_source_check,
    ADD CONSTRAINT lesson_proposal_evidence_source_check
        CHECK (num_nonnulls(verdict_id, interjection_id, finish_check_turn_id, worked_turn_id) = 1);

COMMENT ON COLUMN memory.lesson_proposal_evidence.worked_turn_id IS
    'The turn in which a session proved the method of a worked example. It is no correction: nobody asked for the lesson.';
COMMENT ON COLUMN memory.lesson_proposal_evidence.worked_request_ids IS
    'The requests that show the method and its proof, in order. They carry no foreign key, so the record outlives them.';
COMMENT ON COLUMN memory.lesson_proposal_evidence.worked_independent IS
    'Whether the session found the method by itself: not a continuation of, or part of the same run or issue as, a session already behind the example, and not shown the example before.';

CREATE OR REPLACE VIEW state.project_lessons_waiting AS
WITH waiting AS (
    SELECT 'raw_to_daily' AS purpose, l.project_id, l.id AS lesson_id, l.revision,
           l.created_at AS since
      FROM memory.lessons l
     WHERE l.stage_id = 1 AND l.embedded_at IS NULL
       AND l.source_id NOT IN (SELECT s.id FROM memory.lesson_sources s
                                WHERE s.code IN ('carry', 'worked_example'))
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_shape_findings f
                        WHERE f.lesson_id = l.id AND f.resolution IS NULL)
    UNION ALL
    SELECT 'daily_to_long_term', l.project_id, l.id, l.revision, coalesce(l.embedded_at, l.created_at)
      FROM memory.lessons l
     WHERE l.stage_id = 2 AND l.archived_at IS NULL
       AND l.source_id NOT IN (SELECT id FROM memory.lesson_sources WHERE code = 'worked_example')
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
    'mike#799: each lesson that waits to move to daily or to long-term, since when, and until when a refusal holds it back. A worked example never waits here: a second session that proves the same method makes it daily.';

-- Independent evidence must still hold when a draft is read or an example is offered.
-- Re-evaluate it after corrections, changes of project and the withdrawal of a source.
CREATE VIEW memory.worked_example_support AS
SELECT e.lesson_id, count(DISTINCT t.session_id) AS sessions
  FROM memory.lesson_proposal_evidence e
  JOIN memory.lessons x ON x.id = e.lesson_id
  JOIN memory.lesson_sources src ON src.id = x.source_id AND src.code = 'worked_example'
  JOIN memory.operator_turns t ON t.id = e.worked_turn_id AND t.project_id = x.project_id
  JOIN sessions.sessions s ON s.id = t.session_id AND s.project_id = x.project_id
 WHERE e.worked_independent
   AND t.reaction IS DISTINCT FROM 'corrected'
   AND x.topic ~ '^technique:[a-z0-9]+(-[a-z0-9]+)*$'
   AND x.archived_at IS NULL AND x.retired_at IS NULL
   AND (x.expires_at IS NULL OR x.expires_at > now())
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_shape_findings f
                    WHERE f.lesson_id = x.id AND f.resolution IS NULL)
   AND NOT EXISTS (
       SELECT 1
         FROM memory.lesson_relations r
         JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'contradicts'
         JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code <> 'rejected'
        WHERE x.id IN (r.from_lesson_id, r.to_lesson_id))
 GROUP BY e.lesson_id;

COMMENT ON VIEW memory.worked_example_support IS
    'Number of independent source sessions still supporting an active, undisputed worked example.';
