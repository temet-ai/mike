-- #626 change A: validate the constraints the previous migration added NOT VALID. VALIDATE takes
-- SHARE UPDATE EXCLUSIVE, which does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_kind_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_kind_rule_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_seat_role_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_ended_reason_check;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_parent_session_id_fkey;
