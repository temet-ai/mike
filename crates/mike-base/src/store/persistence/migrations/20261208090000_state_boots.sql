-- #632: the state schema, and one row per mike boot so a burst after a restart can be traced to it.
-- Each boot records its machine, build, generation, the newest migration it embeds, the database tier,
-- the LLM links it loaded as open and how long the boot load took; at shutdown the writer adds the stop
-- time and how many state writes it could not save.
CREATE SCHEMA IF NOT EXISTS state;

CREATE TABLE IF NOT EXISTS state.boots (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    machine_uuid uuid NOT NULL REFERENCES projects.machines (machine_uuid),
    instance_id text,
    boot_generation uuid NOT NULL UNIQUE,
    build_version text,
    build_sha text,
    started_at timestamptz NOT NULL DEFAULT now(),
    migration_version bigint,
    db_tier text NOT NULL CHECK (db_tier IN ('shared', 'local_fallback')),
    open_links jsonb NOT NULL DEFAULT '[]'::jsonb,
    boot_load_ms integer,
    stopped_at timestamptz,
    unsaved_at_stop integer
);

CREATE INDEX IF NOT EXISTS idx_state_boots_machine_started
    ON state.boots (machine_uuid, started_at DESC);
