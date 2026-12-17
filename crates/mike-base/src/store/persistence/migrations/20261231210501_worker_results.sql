-- What a worker's last pass did, when a pass last stored something, and the words of the check that
-- refused a worker its role. skip_detail belongs to last_skip and is cleared with it.
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.workers
    ADD COLUMN IF NOT EXISTS skip_detail text,
    ADD COLUMN IF NOT EXISTS last_result jsonb,
    ADD COLUMN IF NOT EXISTS last_useful_at timestamptz;
