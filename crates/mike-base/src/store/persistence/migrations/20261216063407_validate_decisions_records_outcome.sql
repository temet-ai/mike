-- #634: validate the decisions.records outcome check the previous migration added NOT VALID.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.records VALIDATE CONSTRAINT records_outcome_check;
