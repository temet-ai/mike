-- #671: every machine runs #628, which reads a skill install's machine name from projects.machines
-- by machine_uuid. The text copy and the trigger that filled it for older builds go.
SET LOCAL lock_timeout = '10s';

DROP TRIGGER IF EXISTS skill_installs_fill_machine_name ON memory.skill_installs;
DROP FUNCTION IF EXISTS memory.skill_installs_fill_machine_name();
ALTER TABLE memory.skill_installs DROP COLUMN IF EXISTS machine_name;
