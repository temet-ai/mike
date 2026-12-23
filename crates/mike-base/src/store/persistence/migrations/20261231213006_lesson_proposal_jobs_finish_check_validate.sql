-- Validate the checks lesson_proposal_jobs gained NOT VALID. VALIDATE does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposal_jobs VALIDATE CONSTRAINT lesson_proposal_jobs_source_check;
ALTER TABLE memory.lesson_proposal_jobs VALIDATE CONSTRAINT lesson_proposal_jobs_status_check;
ALTER TABLE memory.lesson_proposal_jobs VALIDATE CONSTRAINT lesson_proposal_jobs_awaiting_repeat_check;
