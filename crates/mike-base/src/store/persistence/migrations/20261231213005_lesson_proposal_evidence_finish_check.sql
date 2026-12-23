-- A lesson's evidence can also be a check in which a session found something left out.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_evidence
    ADD COLUMN finish_check_turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE CASCADE,
    ADD CONSTRAINT lesson_proposal_evidence_finish_check_turn_id_key UNIQUE (finish_check_turn_id),
    DROP CONSTRAINT lesson_proposal_evidence_source_check,
    ADD CONSTRAINT lesson_proposal_evidence_source_check
        CHECK (num_nonnulls(verdict_id, interjection_id, finish_check_turn_id) = 1) NOT VALID;
