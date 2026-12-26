-- #718: a finished page with the operator's messages is not served once one of them may have been left out.
--
-- The page takes minutes to work out. So what counts is when its messages were read, by the clock of the
-- database, and not when it was stored.
SET LOCAL lock_timeout = '2s';

ALTER TABLE eval.repeat_results
    ADD COLUMN claimed_at timestamptz,
    ADD COLUMN read_at    timestamptz;

COMMENT ON COLUMN eval.repeat_results.claimed_at IS
    'When the newest renewal was claimed. It reads the messages after that.';
COMMENT ON COLUMN eval.repeat_results.read_at IS
    'The messages in result were read after this. A result is served only while no session or turn was left out since. NULL: not known, so any one that is left out now counts.';
