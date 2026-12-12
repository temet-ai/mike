SET LOCAL lock_timeout = '2s';

ALTER TABLE llm.calls VALIDATE CONSTRAINT calls_outcome_check;
ALTER TABLE decisions.records VALIDATE CONSTRAINT records_outcome_check;
ALTER TABLE llm.call_admissions VALIDATE CONSTRAINT call_admissions_outcome_check;
