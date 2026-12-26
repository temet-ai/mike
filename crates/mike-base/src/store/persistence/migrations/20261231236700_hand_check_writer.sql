-- #718: a check by hand names its checker in free text, so nobody knows who wrote it. The label's writer
-- says so, as decisions.verdict_writer does since 20261231236000.
SET LOCAL lock_timeout = '5s';

ALTER TABLE decisions.label_writers
    DROP CONSTRAINT IF EXISTS label_writers_writer_check,
    ADD CONSTRAINT label_writers_writer_check CHECK (writer = ANY (ARRAY[
        'operator', 'git', 'session', 'code', 'claude', 'jev', 'our_model', 'mixed', 'unknown']));

UPDATE decisions.label_writers SET writer = 'unknown' WHERE label_source = 'hand_verdict';
