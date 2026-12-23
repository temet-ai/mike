-- mike#884: a folder that is no repository and holds two or more repositories is a project of its own.
-- Its location keeps the remotes of the repositories directly in it, by which the same folder is found
-- on another machine. The column is NULL for every other location. The project is only for sessions in
-- the folder itself, so a session below it stays where it was without the location: by path the location
-- matches only its exact root, like one that holds other projects' locations, and it does not make a
-- top-level home folder one that holds projects.
SET LOCAL lock_timeout = '2s';

ALTER TABLE projects.locations ADD COLUMN repository_origins text[];

COMMENT ON COLUMN projects.locations.repository_origins IS
    'mike#884: the remotes, sorted, of the repositories directly in this folder, when the folder is no repository and holds two or more; NULL for any other location. A repository without a remote adds nothing.';

CREATE OR REPLACE FUNCTION projects.location_holds_projects(location uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM projects.locations folder
         WHERE folder.location_uuid = location AND folder.repository_origins IS NOT NULL)
    OR EXISTS (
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

CREATE OR REPLACE FUNCTION projects.folder_holds_projects(machine uuid, folder text) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM projects.locations l
          JOIN projects.projects p ON p.id = l.project_id
         WHERE l.machine_uuid = machine
           AND l.gone_at IS NULL
           AND l.repository_origins IS NULL
           AND NOT starts_with(p.project_path, 'machine:')
           AND starts_with(rtrim(l.root_path, '/') || '/', rtrim(folder, '/') || '/'))
$$;

CREATE OR REPLACE FUNCTION projects.unresolved_breakdown(
    p_machine uuid, p_since timestamptz, p_until timestamptz)
RETURNS TABLE (bucket text, reason text, sessions bigint)
LANGUAGE sql STABLE AS $$
WITH s AS (
  SELECT s.session_uuid, s.machine_uuid, s.location_uuid, s.project_resolution,
         NULLIF(rtrim(s.cwd, '/'), '') AS cwd
    FROM sessions.sessions s
   WHERE s.first_seen >= p_since AND s.first_seen < p_until
     AND (p_machine IS NULL OR s.machine_uuid = p_machine)
), shaped AS (
  SELECT s.*,
         projects.session_is_automatic(s.project_resolution, s.location_uuid) AS automatic,
         COALESCE((s.cwd || '/') ~ '^(/tmp/|/var/folders/|/private/tmp/|/private/var/folders/|__)'
                  OR ((s.cwd || '/') ~ '(/\.cache/|/\.local/state/|/warm/cwd|\{parent\})'
                      AND (s.cwd || '/') !~ '/\.local/state/temet-work/worktrees/'), false) AS transient,
         substring(s.cwd from
           '/claude-[0-9]+/[^/]+/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/scratchpad(/|$)')::uuid
           AS parent_uuid,
         substring(s.cwd from '^(/home/[^/]+|/Users/[^/]+|/root)(/|$)') AS home_root
    FROM s
), expected AS (
  SELECT sh.*, parent.location_uuid AS parent_location, win.location_uuid AS winner,
         home.location_uuid AS home_location
    FROM shaped sh
    LEFT JOIN LATERAL (
      SELECT ps.location_uuid
        FROM sessions.sessions ps
        JOIN projects.locations pl ON pl.location_uuid = ps.location_uuid AND pl.gone_at IS NULL
       WHERE ps.session_uuid = sh.parent_uuid AND ps.session_uuid <> sh.session_uuid
    ) parent ON sh.parent_uuid IS NOT NULL
    LEFT JOIN LATERAL (
      SELECT l.location_uuid
        FROM projects.locations l
        JOIN projects.projects lp ON lp.id = l.project_id
       WHERE l.machine_uuid = sh.machine_uuid AND l.gone_at IS NULL
         AND (rtrim(l.root_path, '/') = sh.cwd
              OR (starts_with(sh.cwd, rtrim(l.root_path, '/') || '/')
                  AND l.repository_origins IS NULL
                  AND NOT starts_with(lp.project_path, 'machine:')
                  AND NOT EXISTS (
                      SELECT 1 FROM projects.locations held
                       WHERE held.machine_uuid = l.machine_uuid AND held.gone_at IS NULL
                         AND held.project_id <> l.project_id
                         AND starts_with(held.root_path, rtrim(l.root_path, '/') || '/'))))
       ORDER BY length(rtrim(l.root_path, '/')) DESC, l.location_uuid
       LIMIT 1
    ) win ON sh.machine_uuid IS NOT NULL AND sh.cwd IS NOT NULL
    LEFT JOIN LATERAL (
      SELECT l.location_uuid
        FROM projects.locations l
        JOIN projects.projects lp ON lp.id = l.project_id
       WHERE l.machine_uuid = sh.machine_uuid AND l.gone_at IS NULL
         AND starts_with(lp.project_path, 'machine:')
         AND (rtrim(l.root_path, '/') = sh.cwd OR starts_with(sh.cwd, rtrim(l.root_path, '/') || '/'))
         AND NOT EXISTS (
             SELECT 1 FROM projects.locations other
               JOIN projects.projects op ON op.id = other.project_id
              WHERE other.machine_uuid = sh.machine_uuid AND other.gone_at IS NULL
                AND other.repository_origins IS NULL
                AND NOT starts_with(op.project_path, 'machine:')
                AND starts_with(other.root_path || '/', sh.home_root || '/'
                      || split_part(substr(sh.cwd, length(sh.home_root) + 2), '/', 1) || '/'))
       ORDER BY length(rtrim(l.root_path, '/')) DESC, l.location_uuid
       LIMIT 1
    ) home ON sh.machine_uuid IS NOT NULL AND sh.cwd IS NOT NULL AND sh.home_root IS NOT NULL
              AND NOT sh.transient
), judged AS (
  SELECT e.*,
         CASE WHEN e.parent_location IS NOT NULL THEN 'parent'
              WHEN e.winner IS NOT NULL THEN 'winner'
              WHEN e.home_location IS NOT NULL THEN 'home'
         END AS expected_from,
         COALESCE(e.parent_location, e.winner, e.home_location) AS expected_location,
         COALESCE(stored.gone_at IS NOT NULL, false) AS stored_gone
    FROM expected e
    LEFT JOIN projects.locations stored ON stored.location_uuid = e.location_uuid
)
SELECT bucket AS bucket, reason AS reason, count(*) AS sessions
  FROM (
    SELECT CASE WHEN NOT j.automatic THEN 'operator'
                WHEN j.location_uuid IS NULL THEN 'unresolved'
                ELSE 'located' END AS bucket,
           CASE WHEN NOT j.automatic THEN 'assigned'
                WHEN j.machine_uuid IS NULL THEN 'no_machine'
                WHEN j.location_uuid IS NOT NULL THEN
                  CASE WHEN j.cwd IS NULL THEN 'no_cwd'
                       WHEN j.stored_gone THEN 'gone_location'
                       WHEN j.location_uuid IS DISTINCT FROM j.expected_location THEN 'misplaced'
                       WHEN j.expected_from = 'winner' THEN 'placed'
                       ELSE 'placed_by_parent_or_home' END
                WHEN j.cwd IS NULL THEN 'no_cwd'
                WHEN j.expected_from IN ('parent', 'home') THEN 'placed_by_parent_or_home'
                WHEN j.expected_from = 'winner' THEN 'under_known_location'
                WHEN j.transient THEN 'transient_folder'
                ELSE 'other' END AS reason
      FROM judged j
  ) r
 GROUP BY bucket, reason
 ORDER BY bucket, reason
$$;
