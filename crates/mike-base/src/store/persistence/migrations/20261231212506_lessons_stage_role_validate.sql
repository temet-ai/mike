-- #697: validate the checks memory.lessons gained NOT VALID. VALIDATE does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lessons VALIDATE CONSTRAINT lessons_audience_check;
ALTER TABLE memory.lessons VALIDATE CONSTRAINT lessons_audience_role_check;
