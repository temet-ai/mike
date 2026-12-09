-- #634: validate the llm.calls outcome check the actor migration added NOT VALID.
SET LOCAL lock_timeout = '2s';

ALTER TABLE llm.calls VALIDATE CONSTRAINT calls_outcome_check;
