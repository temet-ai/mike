-- #697: a lesson's evidence is a judge verdict or an interjection.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_evidence ALTER COLUMN verdict_id DROP NOT NULL;
ALTER TABLE memory.lesson_proposal_evidence
    ADD COLUMN interjection_id bigint REFERENCES memory.interjections(id) ON DELETE CASCADE,
    ADD CONSTRAINT lesson_proposal_evidence_interjection_id_key UNIQUE (interjection_id),
    ADD CONSTRAINT lesson_proposal_evidence_source_check
        CHECK (num_nonnulls(verdict_id, interjection_id) = 1) NOT VALID;
