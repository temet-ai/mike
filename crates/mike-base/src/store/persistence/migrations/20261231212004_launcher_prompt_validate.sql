-- #696: validate the checks the previous migrations added NOT VALID.
SET LOCAL lock_timeout = '2s';

ALTER TABLE prompt_kinds.classifications VALIDATE CONSTRAINT classifications_rule_check;
ALTER TABLE memory.turn_facts VALIDATE CONSTRAINT turn_facts_prompt_kind_check;
ALTER TABLE memory.turn_facts VALIDATE CONSTRAINT turn_facts_prompt_kind_at_close_check;
ALTER TABLE memory.turn_facts VALIDATE CONSTRAINT turn_facts_prompt_rule_check;
ALTER TABLE memory.turn_facts VALIDATE CONSTRAINT turn_facts_prompt_rule_at_close_check;
ALTER TABLE memory.operator_turns VALIDATE CONSTRAINT operator_turns_opened_by_check;
