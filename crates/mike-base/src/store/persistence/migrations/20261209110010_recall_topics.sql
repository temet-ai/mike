-- Project state (#627): recall's topic memory, keyed by project id, kept across restarts
-- and shared between machines. mapped NULL is a negative answer ("asked, nothing known").
-- Readers keep the old store's limits: a positive answer lives 24 h, a negative one 1 h,
-- at most 2,000 entries. Every change bumps the 'recall_topics' generation, and running
-- readers reload the live rows.
CREATE TABLE IF NOT EXISTS memory.recall_topics (
    project_id bigint NOT NULL REFERENCES projects.projects(id) ON DELETE CASCADE,
    topic      text NOT NULL,
    mapped     text,
    seen_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, topic)
);
CREATE INDEX IF NOT EXISTS recall_topics_seen ON memory.recall_topics (seen_at DESC);

DROP TRIGGER IF EXISTS trg_recall_topics_generation_ins ON memory.recall_topics;
CREATE TRIGGER trg_recall_topics_generation_ins
    AFTER INSERT ON memory.recall_topics REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('recall_topics');

DROP TRIGGER IF EXISTS trg_recall_topics_generation_upd ON memory.recall_topics;
CREATE TRIGGER trg_recall_topics_generation_upd
    AFTER UPDATE ON memory.recall_topics REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('recall_topics');

DROP TRIGGER IF EXISTS trg_recall_topics_generation_del ON memory.recall_topics;
CREATE TRIGGER trg_recall_topics_generation_del
    AFTER DELETE ON memory.recall_topics REFERENCING OLD TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('recall_topics');
