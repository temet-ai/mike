-- #632: a lease-held worker's progress cursor, shared across machines, so the next lease holder
-- carries on from it.
CREATE TABLE IF NOT EXISTS state.worker_memos (
    worker text NOT NULL CHECK (worker IN ('supply_verdict')),
    key text NOT NULL,
    value jsonb NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (worker, key)
);
