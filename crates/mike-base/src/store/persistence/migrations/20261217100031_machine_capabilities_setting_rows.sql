-- #633: the machine probe writes one 'setting:<key>' row per checked setting in force, whether this
-- machine can run what the setting names; the check list allows that prefix besides the fixed names.
SET LOCAL lock_timeout = '2s';

ALTER TABLE projects.machine_capabilities
    DROP CONSTRAINT IF EXISTS machine_capabilities_capability_check;
ALTER TABLE projects.machine_capabilities
    ADD CONSTRAINT machine_capabilities_capability_check CHECK (
        capability LIKE 'setting:%'
        OR capability IN (
            'provider:openrouter', 'provider:claude', 'provider:codex', 'provider:local', 'provider:agy',
            'cli:claude', 'cli:codex', 'cli:agy',
            'key:openrouter', 'key:local_llm',
            'endpoint:local_llm', 'endpoint:embedder', 'endpoint:reranker'
        )) NOT VALID;
ALTER TABLE projects.machine_capabilities VALIDATE CONSTRAINT machine_capabilities_capability_check;
