-- Validate the check 20261231213000 added NOT VALID. VALIDATE does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts VALIDATE CONSTRAINT turn_facts_finish_check_check;
