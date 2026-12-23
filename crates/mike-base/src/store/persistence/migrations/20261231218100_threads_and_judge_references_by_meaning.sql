-- mike#707: two inputs that were built to be read by meaning and never held what they should.
--
-- Work threads become the built-in knowledge kind work_thread, embedded by the knowledge worker like
-- every other kind. The embedding columns on work.thread_state and work.thread_acceptance_criteria
-- never held a vector, so they and their indexes go.
--
-- memory.session_embeddings.centroid is the centroid of the session's turn chunks on the row's model,
-- also where the display vector is an overview. The session judge picks its reference sessions by it;
-- related_by records that with each verdict. NULL is a row from before this migration.
SET LOCAL statement_timeout = 0;
SET LOCAL lock_timeout = '10s';

ALTER TABLE work.thread_state
    DROP CONSTRAINT thread_state_embedding_consistent,
    DROP COLUMN embedding,
    DROP COLUMN embedding_model,
    DROP COLUMN embedded_at;

ALTER TABLE work.thread_acceptance_criteria
    DROP CONSTRAINT thread_acceptance_criteria_embedding_consistent,
    DROP COLUMN embedding,
    DROP COLUMN embedding_model,
    DROP COLUMN embedded_at;

CREATE VIEW memory.knowledge_body_work_thread_v AS
SELECT t.id AS source_id, t.project_id, 'work_thread:' || t.slug AS reference,
       'work_thread'::text AS label, t.slug AS name,
       concat_ws(E'\n\n', NULLIF(btrim(t.title), ''), NULLIF(btrim(t.goal), ''), NULLIF(btrim(s.tldr), ''),
                 NULLIF(btrim(s.where_we_are), ''), NULLIF(btrim(s.next_up), ''),
                 NULLIF(btrim(s.blockers), ''), NULLIF(btrim(s.open_questions), ''),
                 NULLIF(btrim(s.decisions), ''), NULLIF(btrim(c.criteria_text), '')) AS body
  FROM work.threads t
  JOIN work.thread_state s ON s.thread_id = t.id
  LEFT JOIN work.thread_acceptance_criteria c ON c.thread_id = t.id;

COMMENT ON VIEW memory.knowledge_body_work_thread_v IS
    'The text the knowledge worker embeds for a work thread that has a state: title, goal, the state fields and the acceptance criteria.';

INSERT INTO memory.knowledge_kinds (kind, body_view, settle_secs, built_in, label) VALUES
    ('work_thread', 'memory.knowledge_body_work_thread_v', 0, true, 'work_thread');

WITH added AS (
    INSERT INTO memory.knowledge_kind_watches (kind, watched_table, key_column, update_columns) VALUES
        ('work_thread', 'work.thread_state', 'thread_id',
         '{tldr,where_we_are,next_up,blockers,open_questions,decisions}'),
        ('work_thread', 'work.threads', 'id', '{slug,title,goal,project_id}'),
        ('work_thread', 'work.thread_acceptance_criteria', 'thread_id', '{criteria_text}')
    RETURNING id)
SELECT memory.attach_knowledge_watch(id) FROM added ORDER BY id;

SELECT memory.reconcile_knowledge_items('work_thread');

ALTER TABLE memory.session_embeddings ADD COLUMN centroid vector(768);

UPDATE memory.session_embeddings SET centroid = embedding WHERE source = 'centroid';

COMMENT ON COLUMN memory.session_embeddings.centroid IS
    'The normalised mean of the session''s turn chunks on embedding_model, whatever source the row''s own vector has. NULL while the session has no chunk on that model.';

ALTER TABLE memory.session_knowledge ADD COLUMN related_by text
    CONSTRAINT session_knowledge_related_by_check CHECK (related_by IN ('centroid', 'none'));

COMMENT ON COLUMN memory.session_knowledge.related_by IS
    'How the judge picked related_session_ids: centroid (nearest by session_embeddings.centroid) or none (this judge reads no other session). NULL on rows written before 20261231218100.';

ALTER TABLE state.session_judge_effects ADD COLUMN related_by text;
