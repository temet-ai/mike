-- #631: validate the parent_via check the previous migration added NOT VALID. VALIDATE takes
-- SHARE UPDATE EXCLUSIVE, which does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_parent_via_check;
