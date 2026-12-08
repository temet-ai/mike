-- #629: per worker and hour, how many passes ran, ran with nothing to do, skipped and failed.
-- Rows older than 30 days are deleted by the machine that wrote them.
CREATE TABLE IF NOT EXISTS state.worker_hours (
    machine_uuid uuid NOT NULL REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    worker text NOT NULL,
    hour timestamptz NOT NULL,
    runs integer NOT NULL DEFAULT 0,
    empty_runs integer NOT NULL DEFAULT 0,
    skips integer NOT NULL DEFAULT 0,
    failures integer NOT NULL DEFAULT 0,
    PRIMARY KEY (machine_uuid, worker, hour)
);
