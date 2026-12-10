-- #665: every machine writes a located session with its machine (#630), so the fill trigger that
-- kept older binaries' location writes valid goes. A located row with no machine is now refused
-- by sessions_located_has_machine.
SET LOCAL lock_timeout = '5s';
DROP TRIGGER IF EXISTS sessions_fill_machine_from_location ON sessions.sessions;
DROP FUNCTION IF EXISTS sessions.fill_machine_from_location();
