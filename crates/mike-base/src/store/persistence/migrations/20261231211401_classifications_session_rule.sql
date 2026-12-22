-- #696: rule 'session' is a kind the session decided: a print run's prompt, or the first prompt of
-- a session a program launched. Rule 'a' stays a marker in the text. Validated in 20261231211404.
SET LOCAL lock_timeout = '2s';

ALTER TABLE prompt_kinds.classifications DROP CONSTRAINT IF EXISTS classifications_rule_check;
ALTER TABLE prompt_kinds.classifications ADD CONSTRAINT classifications_rule_check
    CHECK (rule IN ('a', 'c', 'envelope', 'session')) NOT VALID;
