-- Project state (#627): the one lookup from (machine, path) to a location, and the rules
-- it rests on. project_state::LocationIndex applies the same rules in memory; the test
-- location_index_matches_sql_function holds the two together.

-- A location holds other projects (it is a container) when a live location of another
-- project sits strictly below its root on the same machine. Derived, never stored, so no
-- writer order can leave it wrong.
CREATE OR REPLACE FUNCTION projects.location_holds_projects(location uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM projects.locations l
          JOIN projects.projects lp ON lp.id = l.project_id
          JOIN projects.locations held
            ON held.machine_uuid = l.machine_uuid
           AND held.gone_at IS NULL
           AND starts_with(held.root_path, rtrim(l.root_path, '/') || '/')
          JOIN projects.projects hp ON hp.id = held.project_id
         WHERE l.location_uuid = location
           AND COALESCE(hp.merged_into_id, hp.id) <> COALESCE(lp.merged_into_id, lp.id))
$$;

-- A folder holds projects when a live location of a project other than a machine home
-- sits at or below it on the machine. The machine-home binding refuses such folders.
CREATE OR REPLACE FUNCTION projects.folder_holds_projects(machine uuid, folder text) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM projects.locations l
          JOIN projects.projects p ON p.id = l.project_id
         WHERE l.machine_uuid = machine
           AND l.gone_at IS NULL
           AND NOT starts_with(p.project_path, 'machine:')
           AND starts_with(rtrim(l.root_path, '/') || '/', rtrim(folder, '/') || '/'))
$$;

-- The deepest live location on the machine that holds the path, matched on path-component
-- boundaries (/repo-two is not under /repo). A container location and a machine: home
-- match only their exact root. It never goes shallower than floor. Ties: deepest first,
-- then location_uuid.
CREATE OR REPLACE FUNCTION projects.deepest_location(machine uuid, path text, floor text DEFAULT NULL)
RETURNS uuid
LANGUAGE sql STABLE AS $$
    SELECT l.location_uuid
      FROM projects.locations l
      JOIN projects.projects lp ON lp.id = l.project_id
     WHERE l.machine_uuid = machine
       AND l.gone_at IS NULL
       AND (rtrim(l.root_path, '/') = rtrim(path, '/')
            OR (starts_with(rtrim(path, '/'), rtrim(l.root_path, '/') || '/')
                AND NOT starts_with(lp.project_path, 'machine:')
                AND NOT projects.location_holds_projects(l.location_uuid)))
       AND (floor IS NULL OR length(rtrim(l.root_path, '/')) >= length(rtrim(floor, '/')))
     ORDER BY length(rtrim(l.root_path, '/')) DESC, l.location_uuid
     LIMIT 1
$$;

-- An automatic placement may be re-placed. Until every machine runs the project state,
-- an 'operator' stamp that carries a location was written by an old binary's automatic
-- bind, so it counts as automatic.
CREATE OR REPLACE FUNCTION projects.session_is_automatic(resolution text, location uuid) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT resolution <> 'operator' OR location IS NOT NULL
$$;

-- The live project a scoped row's path names, for rows written by binaries that know only
-- the path. Each machine's deepest location that holds the path votes; when they agree
-- that project wins, when they disagree the answer is NULL. Only when no location on any
-- machine holds the path does an exact project_path (a legacy display key) answer.
CREATE OR REPLACE FUNCTION projects.resolve_scope_path(path text) RETURNS bigint
LANGUAGE sql STABLE AS $$
    WITH hits AS (
        SELECT DISTINCT COALESCE(p.merged_into_id, p.id) AS project_id
          FROM projects.machines m
          CROSS JOIN LATERAL (SELECT projects.deepest_location(m.machine_uuid, path) AS location) d
          JOIN projects.locations l ON l.location_uuid = d.location
          JOIN projects.projects p ON p.id = l.project_id
         WHERE path IS NOT NULL
    )
    SELECT CASE
        WHEN path IS NULL THEN NULL
        WHEN EXISTS (SELECT 1 FROM hits) THEN
            CASE WHEN (SELECT count(*) FROM hits) = 1 THEN (SELECT project_id FROM hits) END
        ELSE (SELECT COALESCE(p.merged_into_id, p.id)
                FROM projects.projects p
               WHERE p.project_path = path OR p.project_path = rtrim(path, '/')
               ORDER BY p.project_path = path DESC
               LIMIT 1)
    END
$$;

-- The checkout a fleet or run path names: the one live location on any machine whose root
-- equals the path, or NULL when there is none or more than one.
CREATE OR REPLACE FUNCTION projects.resolve_scope_location(path text) RETURNS uuid
LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN count(*) = 1 THEN (array_agg(l.location_uuid))[1] END
      FROM projects.locations l
     WHERE path IS NOT NULL AND l.gone_at IS NULL
       AND rtrim(l.root_path, '/') = rtrim(path, '/')
$$;

-- Claude Code's folder name for a checkout under <claude_home>/projects: every character
-- that is not an ASCII letter or digit becomes '-' (knowledge_scan::sync::encode_project_dir).
CREATE OR REPLACE FUNCTION projects.claude_project_dir(root text) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT regexp_replace(root, '[^A-Za-z0-9]', '-', 'g')
$$;
