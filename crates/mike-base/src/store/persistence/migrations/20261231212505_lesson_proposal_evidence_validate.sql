-- #697: validate the check lesson_proposal_evidence gained NOT VALID. VALIDATE does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_evidence VALIDATE CONSTRAINT lesson_proposal_evidence_source_check;
