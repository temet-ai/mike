-- #629: each worker's first finished run in each boot, when that run started and finished, and what
-- its record held when the boot started, so a run repeated by a restart can be seen. seeded says last_finished_before came from
-- older run evidence on the first boot that kept records. boot_id has no foreign key: these rows
-- outlive boot pruning. Rows older than 30 days are deleted by the machine that wrote them.
CREATE TABLE IF NOT EXISTS state.worker_boot_runs (
    machine_uuid uuid NOT NULL REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    worker text NOT NULL,
    boot_id bigint NOT NULL,
    first_run_at timestamptz NOT NULL,
    first_finished_at timestamptz,
    first_due text,
    first_window_start timestamptz,
    last_finished_before timestamptz,
    last_window_before timestamptz,
    seeded boolean NOT NULL DEFAULT false,
    PRIMARY KEY (machine_uuid, worker, boot_id)
);
