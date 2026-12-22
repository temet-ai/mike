-- #695: validate the constraints the previous migration added NOT VALID. VALIDATE takes SHARE UPDATE
-- EXCLUSIVE, which does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_launcher_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_launcher_rule_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_launched_for_check;
