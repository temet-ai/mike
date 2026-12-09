-- #645: a project's check commands (test, build, lint). The operator sets them with
-- `mike project checks`; a fleet's check.test_command fills the test command when the
-- operator set none. A fleet never overwrites an operator's command.
SET LOCAL lock_timeout = '5s';

CREATE TABLE projects.project_checks (
    project_id bigint NOT NULL REFERENCES projects.projects (id) ON DELETE CASCADE,
    kind text NOT NULL CHECK (kind IN ('test', 'build', 'lint')),
    command text NOT NULL CHECK (btrim(command) <> ''),
    set_by text NOT NULL CHECK (set_by IN ('operator', 'fleet')),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, kind)
);
