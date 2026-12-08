-- #629: the mike boot that ran each Wright check, so a run can be traced to the build behind it.
-- No foreign key: check runs outlive boot pruning.
SET LOCAL lock_timeout = '5s';

ALTER TABLE wright.check_runs ADD COLUMN IF NOT EXISTS boot_id bigint;
