-- #630: clear machines mike does not know; the fill trigger gives located rows their location's
-- machine again. Then validate.
SET LOCAL lock_timeout = '5s';
UPDATE sessions.sessions s
   SET machine_uuid = NULL
 WHERE s.machine_uuid IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM projects.machines m WHERE m.machine_uuid = s.machine_uuid);
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_machine_fkey;
