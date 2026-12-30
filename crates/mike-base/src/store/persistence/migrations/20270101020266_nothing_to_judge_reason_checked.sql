-- Reads the table under a lock that lets writes through, which is why it is not part of 20270101020265.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.operator_turns
    VALIDATE CONSTRAINT operator_turns_judge_failure_reason_check;
