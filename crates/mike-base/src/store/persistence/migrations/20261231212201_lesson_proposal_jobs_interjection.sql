-- #697: a proposal job comes from a judge verdict or from an interjection, so verdict_id can no
-- longer be the primary key. It stays unique, which is what ON CONFLICT (verdict_id) needs.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_jobs DROP CONSTRAINT IF EXISTS lesson_proposal_jobs_pkey;
ALTER TABLE memory.lesson_proposal_jobs ALTER COLUMN verdict_id DROP NOT NULL;
ALTER TABLE memory.lesson_proposal_jobs
    ADD COLUMN id bigint GENERATED ALWAYS AS IDENTITY,
    ADD COLUMN interjection_id bigint REFERENCES memory.interjections(id) ON DELETE CASCADE,
    ADD CONSTRAINT lesson_proposal_jobs_pkey PRIMARY KEY (id),
    ADD CONSTRAINT lesson_proposal_jobs_verdict_id_key UNIQUE (verdict_id),
    ADD CONSTRAINT lesson_proposal_jobs_interjection_id_key UNIQUE (interjection_id),
    ADD CONSTRAINT lesson_proposal_jobs_source_check
        CHECK (num_nonnulls(verdict_id, interjection_id) = 1) NOT VALID;
COMMENT ON TABLE memory.lesson_proposal_jobs IS
    'One durable replay job per source, a judge verdict or an interjection; nullable cost and generation ID reflect absent provider usage metadata.';
