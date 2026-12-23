-- mike#884: a folder can become a project after sessions have worked in it. Those sessions move to the new
-- project, but the work threads they wrote stayed with the project they had before, where nobody looks for
-- them any more. A thread goes along now when none of its sessions works in its project, at least half of
-- those that have a folder work below that project's folder, and the thread is older than the location it
-- would go to. It goes where the last of them works. A younger thread stays, because it may have been
-- written for the project above on purpose; that also leaves one behind whose session came late to a
-- location that was there before. A thread that a waiting condition names stays too. A name the new project
-- already has gets the thread's id added.
-- Until 23 December 2026 tether filed a thread under the folder above even when the session's own folder
-- was a project already. misfiled takes those along too; only this migration asks for it.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION work.threads_follow_sessions(misfiled boolean) RETURNS bigint
LANGUAGE sql VOLATILE AS $$
WITH written AS (
    SELECT t.id, t.slug, t.project_id, t.created_at, ts.last_seen_at,
           l.location_uuid, l.created_at AS located_at,
           COALESCE(p.merged_into_id, p.id) AS works_in,
           starts_with(l.root_path || '/', rtrim(own.project_path, '/') || '/')
           OR EXISTS (SELECT 1
                        FROM projects.locations above
                       WHERE above.project_id = t.project_id
                         AND above.machine_uuid = l.machine_uuid
                         AND starts_with(l.root_path, rtrim(above.root_path, '/') || '/')) AS below
      FROM work.threads t
      JOIN projects.projects own ON own.id = t.project_id
      JOIN work.thread_sessions ts ON ts.thread_id = t.id
      JOIN sessions.sessions s ON s.session_uuid = ts.session_uuid
      JOIN projects.projects p ON p.id = s.project_id
      LEFT JOIN projects.locations l ON l.location_uuid = s.location_uuid
), left_behind AS (
    SELECT id
      FROM written
     GROUP BY id
    HAVING NOT bool_or(works_in = project_id)
       AND 2 * count(*) FILTER (WHERE below) >= count(location_uuid)
), goes_to AS (
    SELECT DISTINCT ON (w.id) w.id, w.slug, w.works_in
      FROM written w
      JOIN left_behind b ON b.id = w.id
     WHERE w.below
       AND (misfiled OR w.created_at < w.located_at)
       AND NOT EXISTS (SELECT 1 FROM launch.conditions c
                        WHERE c.project_id = w.project_id AND c.thread_slug = w.slug
                          AND c.state = 'armed')
     ORDER BY w.id, w.last_seen_at DESC
), named AS (
    SELECT g.id, g.works_in,
           EXISTS (SELECT 1 FROM work.threads other
                    WHERE other.project_id = g.works_in AND other.slug = g.slug)
           OR row_number() OVER (PARTITION BY g.works_in, g.slug ORDER BY g.id) > 1 AS taken
      FROM goes_to g
), followed AS (
    UPDATE work.threads t
       SET project_id = n.works_in,
           slug = CASE WHEN n.taken THEN left(t.slug, 90) || '-moved-' || t.id ELSE t.slug END
      FROM named n
     WHERE n.id = t.id AND t.project_id <> n.works_in
    RETURNING t.id
)
SELECT count(*) FROM followed
$$;

COMMENT ON FUNCTION work.threads_follow_sessions(boolean) IS
    'mike#884: moves work threads to the project their sessions moved to, and returns how many. With misfiled also those written under the folder above after the session''s folder had become a project.';

SELECT work.threads_follow_sessions(true);
