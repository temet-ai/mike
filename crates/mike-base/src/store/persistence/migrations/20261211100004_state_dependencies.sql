-- #629: one condition per machine, dependency and scope: the capture database, its load, and
-- OpenRouter credit per key scope (a hash prefix of the key, never the key). since moves only
-- when the condition changes; checked_at moves on every observation.
CREATE TABLE IF NOT EXISTS state.dependencies (
    machine_uuid uuid NOT NULL REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    dependency text NOT NULL CHECK (dependency IN ('database', 'database_load', 'openrouter_credit')),
    scope text NOT NULL DEFAULT '',
    condition text NOT NULL,
    since timestamptz NOT NULL DEFAULT now(),
    detail jsonb NOT NULL DEFAULT '{}'::jsonb,
    affects_sessions boolean NOT NULL,
    checked_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_uuid, dependency, scope)
);
