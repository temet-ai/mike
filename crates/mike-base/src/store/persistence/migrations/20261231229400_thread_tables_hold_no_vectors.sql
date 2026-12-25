-- mike#707: work threads are embedded as the knowledge kind work_thread since 20261231228000. The
-- vector columns of their own tables never held a value and stayed only for builds that set them to
-- NULL on every checkpoint. Every machine runs a later build now.
--
-- A build from before 20261231228000 replaced a session's vector and left its centroid as it was, so
-- a row embedded while machines were being deployed can carry the centroid of older chunks. The
-- embed worker fills a missing centroid from the stored chunks.
SET LOCAL lock_timeout = '5s';

UPDATE memory.session_embeddings SET centroid = NULL
 WHERE centroid IS NOT NULL
   AND embedded_at > (SELECT installed_on FROM public._sqlx_migrations WHERE version = 20261231228000);

ALTER TABLE work.thread_state
    DROP COLUMN IF EXISTS embedding,
    DROP COLUMN IF EXISTS embedding_model,
    DROP COLUMN IF EXISTS embedded_at;

ALTER TABLE work.thread_acceptance_criteria
    DROP COLUMN IF EXISTS embedding,
    DROP COLUMN IF EXISTS embedding_model,
    DROP COLUMN IF EXISTS embedded_at;
