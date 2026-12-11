-- #604: the lesson audience pass reserves maintenance model calls like shape and placement, so its
-- refusals are recorded in the same table.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_maintenance_refusals
    DROP CONSTRAINT IF EXISTS lesson_maintenance_refusals_pass_check;
ALTER TABLE memory.lesson_maintenance_refusals
    ADD CONSTRAINT lesson_maintenance_refusals_pass_check
        CHECK (pass IN ('shape', 'placement', 'audience'));
