-- #630: a session whose machine is not its location's machine loses the location and keeps its
-- project, so placement can find it a location on its own machine. Located rows still without a
-- machine take their location's. Then validate.
SET LOCAL lock_timeout = '5s';
UPDATE sessions.sessions s
   SET location_uuid = NULL
  FROM projects.locations l
 WHERE l.location_uuid = s.location_uuid
   AND s.machine_uuid IS NOT NULL
   AND s.machine_uuid <> l.machine_uuid;
UPDATE sessions.sessions s
   SET machine_uuid = l.machine_uuid
  FROM projects.locations l
 WHERE l.location_uuid = s.location_uuid
   AND s.machine_uuid IS NULL;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_location_machine_fkey;
