-- #697: validate the check lesson_proposal_jobs gained NOT VALID. VALIDATE does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_jobs VALIDATE CONSTRAINT lesson_proposal_jobs_source_check;
