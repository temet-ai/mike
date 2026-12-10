-- #633: the unresolved breakdown as one function. Where the sessions first seen in
-- [p_since, p_until) sit, against where the placement rule would put them. p_machine is a
-- machine uuid, or NULL for every machine. Read by project_state::unresolved::breakdown
-- (mike project show --unresolved), scripts/project-breakdown and state.milestone_measures.
--
-- The expected location follows place_session's order:
--   parent: a scratchpad session whose parent session has a live location;
--   winner: the deepest live location on the session's machine that holds its
--           cwd (a container location and a machine: home match only their root);
--   home:   a machine: home location that holds a cwd outside caches and
--           scratch folders, when the cwd's top home folder holds no project;
--   none.
-- Rows: (bucket, reason, sessions).
--   unresolved: automatic sessions with no location, by reason
--               (no_machine, no_cwd, placed_by_parent_or_home, under_known_location,
--                transient_folder, other);
--   located:    automatic sessions with a location
--               (placed, placed_by_parent_or_home, misplaced, no_machine, no_cwd,
--                gone_location: the checkout was deleted, the session keeps it);
--   operator:   sessions an operator assigned, with no location.
SET LOCAL lock_timeout = '2s';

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
         (s.project_resolution <> 'operator' OR s.location_uuid IS NOT NULL) AS automatic,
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

COMMENT ON FUNCTION projects.unresolved_breakdown(uuid, timestamptz, timestamptz) IS
    'mike#633: where the sessions first seen in a period sit against where the placement rule puts them, by bucket and reason.';
