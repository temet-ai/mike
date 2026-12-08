-- #629: one record per worker loop per machine: its cadence, its last start and finish, why it
-- last skipped, and until when it is quiet on purpose. state.worker_roles reads it to tell a quiet
-- or switched-off role from a stopped one. boot_id has no foreign key: a record outlives the
-- pruning of the boot that wrote it.
CREATE TABLE IF NOT EXISTS state.workers (
    machine_uuid uuid NOT NULL REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    worker text NOT NULL,
    role text,
    boot_id bigint,
    cadence_kind text NOT NULL CHECK (cadence_kind IN ('every', 'window', 'window_once', 'event')),
    cadence_secs integer,
    record_interval_secs integer NOT NULL CHECK (record_interval_secs >= 60),
    lease_timeout_secs integer,
    last_started_at timestamptz,
    last_finished_at timestamptz,
    last_outcome text CHECK (last_outcome IN
        ('started', 'ran', 'ran_empty', 'skipped', 'declined', 'failed', 'waiting')),
    last_skip text,
    last_due text CHECK (last_due IN
        ('scheduled', 'window_pass', 'window_once', 'catch_up', 'manual', 'first_ever')),
    last_window_start timestamptz,
    last_trigger text,
    quiet_until timestamptz,
    last_error text,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_uuid, worker)
);
