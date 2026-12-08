-- #628: what each machine can run, one row per machine and capability, written by that machine's
-- probe pass. since moves only when ok flips; checked_at moves on every probe. No row ever holds a
-- key. An insert raises the machine's version, and so does a flip of ok.
CREATE TABLE IF NOT EXISTS projects.machine_capabilities (
    machine_uuid uuid NOT NULL REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    capability text NOT NULL CHECK (capability IN (
        'provider:openrouter', 'provider:claude', 'provider:codex', 'provider:local', 'provider:agy',
        'cli:claude', 'cli:codex', 'cli:agy',
        'key:openrouter', 'key:local_llm',
        'endpoint:local_llm', 'endpoint:embedder', 'endpoint:reranker'
    )),
    ok boolean NOT NULL,
    detail text,
    checked_at timestamptz NOT NULL DEFAULT now(),
    since timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_uuid, capability)
);

CREATE OR REPLACE FUNCTION projects.machine_capabilities_raise_version() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    UPDATE projects.machines SET version = version + 1 WHERE machine_uuid = NEW.machine_uuid;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS machine_capabilities_inserted ON projects.machine_capabilities;
CREATE TRIGGER machine_capabilities_inserted
    AFTER INSERT ON projects.machine_capabilities
    FOR EACH ROW EXECUTE FUNCTION projects.machine_capabilities_raise_version();

DROP TRIGGER IF EXISTS machine_capabilities_flipped ON projects.machine_capabilities;
CREATE TRIGGER machine_capabilities_flipped
    AFTER UPDATE ON projects.machine_capabilities
    FOR EACH ROW WHEN (OLD.ok IS DISTINCT FROM NEW.ok)
    EXECUTE FUNCTION projects.machine_capabilities_raise_version();
