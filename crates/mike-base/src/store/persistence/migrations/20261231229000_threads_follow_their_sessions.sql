-- mike#884: a folder can become a project after sessions have worked in it. Those sessions move to the new
-- project, but the work threads they wrote stayed with the project of the folder above, where nobody looks
-- for them any more. A thread now goes along when none of its sessions works in its project and the folder
-- of its project holds the folder one of them works in; it goes where the last of these works. A thread
-- that a session wrote for another project on purpose stays, because that project's folder does not hold
-- the session's. So does one that a waiting condition names. A name the new project already has gets the
-- thread's id added.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION work.threads_follow_sessions() RETURNS bigint
LANGUAGE sql VOLATILE AS $$
WITH written AS (
    SELECT t.id, t.slug, t.project_id, ts.last_seen_at, l.machine_uuid, l.root_path,
           COALESCE(p.merged_into_id, p.id) AS works_in
      FROM work.threads t
      JOIN work.thread_sessions ts ON ts.thread_id = t.id
      JOIN sessions.sessions s ON s.session_uuid = ts.session_uuid
      JOIN projects.projects p ON p.id = s.project_id
      LEFT JOIN projects.locations l ON l.location_uuid = s.location_uuid
), left_behind AS (
    SELECT DISTINCT ON (w.id) w.id, w.slug, w.works_in
      FROM written w
     WHERE NOT EXISTS (SELECT 1 FROM written home WHERE home.id = w.id AND home.works_in = w.project_id)
       AND EXISTS (SELECT 1
                     FROM projects.locations above
                    WHERE above.project_id = w.project_id
                      AND above.machine_uuid = w.machine_uuid
                      AND starts_with(w.root_path, rtrim(above.root_path, '/') || '/'))
       AND NOT EXISTS (SELECT 1 FROM launch.conditions c
                        WHERE c.project_id = w.project_id AND c.thread_slug = w.slug
                          AND c.state = 'armed')
     ORDER BY w.id, w.last_seen_at DESC
), named AS (
    SELECT b.id, b.works_in,
           EXISTS (SELECT 1 FROM work.threads other
                    WHERE other.project_id = b.works_in AND other.slug = b.slug)
           OR row_number() OVER (PARTITION BY b.works_in, b.slug ORDER BY b.id) > 1 AS taken
      FROM left_behind b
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

COMMENT ON FUNCTION work.threads_follow_sessions() IS
    'mike#884: moves work threads to the project their sessions moved to. Returns how many moved.';

SELECT work.threads_follow_sessions();
