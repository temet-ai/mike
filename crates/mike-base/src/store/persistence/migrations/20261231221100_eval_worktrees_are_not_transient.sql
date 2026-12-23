-- mike#733: temet-work's eval runs check their repositories out under
-- ~/.local/state/temet-work-eval/state/worktrees/, which counted as a transient folder, so a session
-- there was never placed in its project. The rule had a copy in this function and one in stale.rs's
-- query. Both now ask the SQL twins of the two functions in transient.rs. A session whose eval worktree
-- is gone, or whose repository is not known, stays unplaced: the machine's home project does not take it.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION projects.is_transient_folder(path text) RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT (rtrim(path, '/') || '/') ~ '^(/tmp/|/var/folders/|/private/tmp/|/private/var/folders/|__)'
           OR ((rtrim(path, '/') || '/') ~ '(/\.cache/|/\.local/state/|/warm/cwd|\{parent\})'
               AND (rtrim(path, '/') || '/') !~ '/\.local/state/(temet-work|temet-work-eval/state)/worktrees/')
$$;

CREATE FUNCTION projects.home_takes_folder(path text) RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT NOT projects.is_transient_folder(path)
           AND (rtrim(path, '/') || '/') !~ '/\.local/state/temet-work-eval/state/worktrees/'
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
         COALESCE(projects.is_transient_folder(s.cwd), false) AS transient,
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
                  AND (l.origin_url IS NOT NULL
                       OR (l.repository_origins IS NULL
                           AND NOT EXISTS (
                               SELECT 1 FROM projects.locations held
                                WHERE held.machine_uuid = l.machine_uuid AND held.gone_at IS NULL
                                  AND held.project_id <> l.project_id
                                  AND starts_with(held.root_path, rtrim(l.root_path, '/') || '/'))))))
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
              AND projects.home_takes_folder(sh.cwd)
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
