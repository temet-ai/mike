-- A proposal job can also come from a check in which a session found something left out. The rule
-- written for it waits, with its embedding, until another session's find or a lesson matches it.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_jobs
    ADD COLUMN finish_check_turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE CASCADE,
    ADD COLUMN rule_embedding vector(768),
    ADD COLUMN rule_embedding_model text,
    ADD CONSTRAINT lesson_proposal_jobs_finish_check_turn_id_key UNIQUE (finish_check_turn_id),
    DROP CONSTRAINT lesson_proposal_jobs_source_check,
    ADD CONSTRAINT lesson_proposal_jobs_source_check
        CHECK (num_nonnulls(verdict_id, interjection_id, finish_check_turn_id) = 1) NOT VALID,
    DROP CONSTRAINT lesson_proposal_jobs_status_check,
    ADD CONSTRAINT lesson_proposal_jobs_status_check
        CHECK (status IN ('awaiting_embedding', 'awaiting_repeat', 'rejected', 'applied')) NOT VALID,
    ADD CONSTRAINT lesson_proposal_jobs_awaiting_repeat_check
        CHECK (status <> 'awaiting_repeat' OR (finish_check_turn_id IS NOT NULL
            AND rule_embedding IS NOT NULL AND rule_embedding_model IS NOT NULL)) NOT VALID;
COMMENT ON TABLE memory.lesson_proposal_jobs IS
    'One durable replay job per source: a judge verdict, an interjection, or a check in which a session found something left out. Nullable cost and generation ID reflect absent provider usage metadata.';
COMMENT ON COLUMN memory.lesson_proposal_jobs.finish_check_turn_id IS
    'The turn of the check whose answer said what was missing (memory.turn_facts.finish_check = ''found'').';
COMMENT ON COLUMN memory.lesson_proposal_jobs.rule_embedding IS
    'Embedding of the rule written for a find that waits for a repeat (status awaiting_repeat); later finds are compared with it.';
