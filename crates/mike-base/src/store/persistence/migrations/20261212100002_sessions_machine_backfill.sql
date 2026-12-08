-- #630: located sessions with no machine take their location's machine.
SET LOCAL lock_timeout = '5s';
UPDATE sessions.sessions s
   SET machine_uuid = l.machine_uuid
  FROM projects.locations l
 WHERE l.location_uuid = s.location_uuid
   AND s.machine_uuid IS NULL;
