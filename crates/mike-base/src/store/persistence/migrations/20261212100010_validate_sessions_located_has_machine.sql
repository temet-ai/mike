-- #630: located sessions without a machine take their location's. Then validate.
SET LOCAL lock_timeout = '5s';
UPDATE sessions.sessions s
   SET machine_uuid = l.machine_uuid
  FROM projects.locations l
 WHERE l.location_uuid = s.location_uuid
   AND s.machine_uuid IS NULL;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_located_has_machine;
