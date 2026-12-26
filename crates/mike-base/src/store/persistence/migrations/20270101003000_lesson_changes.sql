-- What happened to a lesson after it was written: every change of its text, topic, audience, home or
-- archive reason, with the value it had before. A trigger fills it, so a writer on an older build is
-- seen as well. What people and sessions said about a lesson goes to decisions.evidence.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS memory.lesson_changes (
    id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    lesson_id       bigint NOT NULL REFERENCES memory.lessons(id) ON DELETE CASCADE,
    field           text NOT NULL CHECK (field IN ('text', 'topic', 'audience', 'placement', 'archived')),
    old_value       text,
    new_value       text,
    lesson_revision integer NOT NULL,
    cause           text,
    attempt_id      uuid,
    batch           uuid,
    changed_at      timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT lesson_changes_differ CHECK (old_value IS DISTINCT FROM new_value)
);
CREATE INDEX IF NOT EXISTS lesson_changes_lesson ON memory.lesson_changes (lesson_id, id);
CREATE INDEX IF NOT EXISTS lesson_changes_batch ON memory.lesson_changes (batch) WHERE batch IS NOT NULL;
CREATE INDEX IF NOT EXISTS lesson_changes_topic ON memory.lesson_changes (old_value, id DESC) WHERE field = 'topic';

COMMENT ON COLUMN memory.lesson_changes.cause IS
    'Who changed it, as the writer said in the setting mike.lesson_change. NULL: the writer did not say.';

CREATE INDEX IF NOT EXISTS lesson_changes_attempt ON memory.lesson_changes (attempt_id) WHERE attempt_id IS NOT NULL;
COMMENT ON COLUMN memory.lesson_changes.attempt_id IS
    'The decision that led to it: decisions.attempts.id.';

CREATE OR REPLACE FUNCTION memory.record_lesson_change() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    why jsonb := NULLIF(current_setting('mike.lesson_change', true), '')::jsonb;
BEGIN
    INSERT INTO memory.lesson_changes
           (lesson_id, field, old_value, new_value, lesson_revision, cause, attempt_id, batch)
    SELECT NEW.id, c.field, c.old_value, c.new_value, NEW.revision,
           why ->> 'cause', (why ->> 'attempt_id')::uuid, (why ->> 'batch')::uuid
      FROM (VALUES
             ('text', OLD.text, NEW.text),
             ('topic', OLD.topic, NEW.topic),
             ('audience', COALESCE(OLD.audience_role, OLD.audience), COALESCE(NEW.audience_role, NEW.audience)),
             ('placement', (SELECT p.code FROM memory.lesson_placements p WHERE p.id = OLD.placement_id),
                           (SELECT p.code FROM memory.lesson_placements p WHERE p.id = NEW.placement_id)),
             ('archived', (SELECT r.code FROM memory.lesson_archived_reasons r WHERE r.id = OLD.archived_reason_id),
                          (SELECT r.code FROM memory.lesson_archived_reasons r WHERE r.id = NEW.archived_reason_id))
           ) AS c(field, old_value, new_value)
     WHERE c.old_value IS DISTINCT FROM c.new_value;
    RETURN NULL;
END $$;

CREATE OR REPLACE TRIGGER trg_lessons_record_change
    AFTER UPDATE OF text, topic, audience, audience_role, placement_id, archived_reason_id ON memory.lessons
    FOR EACH ROW
    WHEN (OLD.text IS DISTINCT FROM NEW.text
       OR OLD.topic IS DISTINCT FROM NEW.topic
       OR OLD.audience IS DISTINCT FROM NEW.audience
       OR OLD.audience_role IS DISTINCT FROM NEW.audience_role
       OR OLD.placement_id IS DISTINCT FROM NEW.placement_id
       OR OLD.archived_reason_id IS DISTINCT FROM NEW.archived_reason_id)
    EXECUTE FUNCTION memory.record_lesson_change();

-- Two topics of one project and what became of the question whether they are one.
CREATE TABLE IF NOT EXISTS memory.topic_merges (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id  bigint NOT NULL REFERENCES projects.projects(id) ON DELETE CASCADE,
    from_topic  text NOT NULL,
    to_topic    text NOT NULL,
    status      text NOT NULL CHECK (status IN ('suggested', 'merged', 'undone', 'kept_apart')),
    found_by    text NOT NULL CHECK (found_by IN ('same_name', 'shared_words', 'meaning')),
    probability double precision CHECK (probability BETWEEN 0 AND 1),
    attempt_id  uuid,
    batch       uuid,
    lessons     bigint NOT NULL DEFAULT 0,
    decided_by  text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    decided_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT topic_merges_two_topics CHECK (from_topic <> to_topic),
    CONSTRAINT topic_merges_once UNIQUE (project_id, from_topic, to_topic)
);

-- What a review list showed, and where. A proposal nobody was shown has no opinion on it.
CREATE TABLE IF NOT EXISTS memory.proposal_impressions (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    list        uuid NOT NULL,
    subject     text NOT NULL,
    revision    integer,
    position    integer NOT NULL CHECK (position > 0),
    ordering    text NOT NULL CHECK (ordering IN ('suggested', 'shuffled', 'oldest_first')),
    chance      double precision NOT NULL CHECK (chance > 0 AND chance <= 1),
    accept      double precision,
    attempt_id  uuid,
    shown_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS proposal_impressions_subject ON memory.proposal_impressions (subject, shown_at DESC);

ALTER TABLE memory.lesson_shape_findings
    ADD COLUMN IF NOT EXISTS rule_probability double precision CHECK (rule_probability BETWEEN 0 AND 1);
COMMENT ON COLUMN memory.lesson_shape_findings.rule_probability IS
    'How sure the decision model was that the text states a rule. NULL: it was not asked.';

ALTER TABLE memory.recall_topics ADD COLUMN IF NOT EXISTS policy text;
COMMENT ON COLUMN memory.recall_topics.policy IS
    'Question set and model that gave the mapping. A mapping of another policy is asked again.';

INSERT INTO memory.lesson_archived_reasons (code) VALUES ('covered') ON CONFLICT (code) DO NOTHING;
