SET LOCAL lock_timeout = '2s';

-- One row per change of state.session_work to failed. New evidence reopens the work row and clears
-- its reason, so the row itself cannot say later that it failed or why. A trigger records the change
-- for every statement that makes it, including one sent by an older build.
CREATE TABLE IF NOT EXISTS state.session_work_failures (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    work_id bigint NOT NULL REFERENCES state.session_work(id) ON DELETE CASCADE,
    generation bigint NOT NULL,
    attempts integer NOT NULL,
    retry_reason text NOT NULL,
    failed_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS session_work_failures_work
    ON state.session_work_failures (work_id);
CREATE INDEX IF NOT EXISTS session_work_failures_failed_at
    ON state.session_work_failures (failed_at);

CREATE OR REPLACE FUNCTION state.record_session_work_failure()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO state.session_work_failures (work_id, generation, attempts, retry_reason)
    VALUES (NEW.id, NEW.claimed_generation, NEW.attempts, NEW.retry_reason);
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_session_work_failed
AFTER UPDATE OF status ON state.session_work FOR EACH ROW
WHEN (NEW.status = 'failed' AND OLD.status IS DISTINCT FROM 'failed')
EXECUTE FUNCTION state.record_session_work_failure();
