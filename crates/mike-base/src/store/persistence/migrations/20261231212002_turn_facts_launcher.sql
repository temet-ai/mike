-- #696: turn facts of a turn a program's prompt opened carry prompt kind 'launcher', and rule
-- 'session' when the session decided it. Validated in 20261231212004.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts DROP CONSTRAINT IF EXISTS turn_facts_prompt_kind_check;
ALTER TABLE memory.turn_facts ADD CONSTRAINT turn_facts_prompt_kind_check
    CHECK (prompt_kind IN ('genuine', 'launcher', 'empty', 'peer-message', 'loop-wakeup',
                           'channel-wake', 'task-notification', 'background-event', 'tool-loaded',
                           'hook-feedback', 'compaction', 'analysis-probe', 'session-recap'))
    NOT VALID;

ALTER TABLE memory.turn_facts DROP CONSTRAINT IF EXISTS turn_facts_prompt_kind_at_close_check;
ALTER TABLE memory.turn_facts ADD CONSTRAINT turn_facts_prompt_kind_at_close_check
    CHECK (prompt_kind_at_close IN ('genuine', 'launcher', 'empty', 'peer-message', 'loop-wakeup',
                                    'channel-wake', 'task-notification', 'background-event',
                                    'tool-loaded', 'hook-feedback', 'compaction', 'analysis-probe',
                                    'session-recap'))
    NOT VALID;

ALTER TABLE memory.turn_facts DROP CONSTRAINT IF EXISTS turn_facts_prompt_rule_check;
ALTER TABLE memory.turn_facts ADD CONSTRAINT turn_facts_prompt_rule_check
    CHECK (prompt_rule IN ('a', 'b', 'ab', 'c', 'envelope', 'session')) NOT VALID;

ALTER TABLE memory.turn_facts DROP CONSTRAINT IF EXISTS turn_facts_prompt_rule_at_close_check;
ALTER TABLE memory.turn_facts ADD CONSTRAINT turn_facts_prompt_rule_at_close_check
    CHECK (prompt_rule_at_close IN ('a', 'b', 'ab', 'c', 'envelope', 'session')) NOT VALID;
