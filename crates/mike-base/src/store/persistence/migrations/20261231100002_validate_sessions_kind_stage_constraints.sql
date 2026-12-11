-- #604: validate the constraints the stage migration added NOT VALID; this takes SHARE UPDATE
-- EXCLUSIVE, which does not block writers.
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_kind_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_kind_rule_check;
