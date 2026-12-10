-- Project state, stage B (#663): rules, fleets and runs whose path names no live project are
-- copied here before stage B stops reading paths. A rule copied here is soft-deleted; a fleet
-- or run stays in place with no project. row_key is the row's natural key (rules.uuid,
-- launch.fleets.fleet_uuid, launch.runs.run_id). reason: 'ambiguous' when the machines'
-- locations name more than one project, 'unmatched' when they name none.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS projects.retired_scoped_rows (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    table_name text NOT NULL CHECK (table_name IN ('rules.rules', 'launch.fleets', 'launch.runs')),
    row_key    text NOT NULL,
    row        jsonb NOT NULL,
    reason     text NOT NULL CHECK (reason IN ('ambiguous', 'unmatched')),
    retired_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (table_name, row_key)
);

COMMENT ON TABLE projects.retired_scoped_rows IS
    'mike#663: rules, fleets and runs whose project_path resolved to no live project when stage B stopped reading paths. Rules here are soft-deleted; fleets and runs are kept with no project.';

-- Why a path names no project: more than one project among the machines' deepest locations
-- that hold it, or none.
CREATE OR REPLACE FUNCTION projects.scope_path_reason(path text) RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN count(DISTINCT COALESCE(p.merged_into_id, p.id)) > 1 THEN 'ambiguous'
                ELSE 'unmatched' END
      FROM projects.machines m
      CROSS JOIN LATERAL (SELECT projects.deepest_location(m.machine_uuid, path) AS location) d
      JOIN projects.locations l ON l.location_uuid = d.location
      JOIN projects.projects p ON p.id = l.project_id
$$;

-- The path a person is shown for a scoped row: its location's root, else its project's
-- display key. Stage B writers leave project_path NULL; the reconcile trigger fills it from
-- this so stage A readers, and the NOT NULL launch.fleets.project_path, still get a value.
CREATE OR REPLACE FUNCTION projects.scope_display_path(project bigint, location uuid) RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT COALESCE(
        (SELECT l.root_path FROM projects.locations l WHERE l.location_uuid = location),
        (SELECT t.project_path
           FROM projects.projects p
           JOIN projects.projects t ON t.id = COALESCE(p.merged_into_id, p.id)
          WHERE p.id = project))
$$;

-- Copies a rules row into retired_scoped_rows. Used by the rules trigger for rows old
-- binaries write with a path that names no project.
CREATE OR REPLACE FUNCTION projects.retire_scoped_row(tbl text, key text, body jsonb, path text)
RETURNS void
LANGUAGE sql AS $$
    INSERT INTO projects.retired_scoped_rows (table_name, row_key, row, reason)
    VALUES (tbl, key, body, projects.scope_path_reason(path))
    ON CONFLICT (table_name, row_key) DO UPDATE
       SET row = EXCLUDED.row, reason = EXCLUDED.reason, retired_at = now()
$$;
