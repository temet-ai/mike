-- Project state, stage C (#664): a fleet's comms thread finds its project by the fleet's
-- project_id, then by its launch session's project. The path branch goes before
-- launch.fleets.project_path is dropped.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION mailbox.fleet_project_id(p_fleet_uuid uuid) RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT COALESCE(
        (SELECT COALESCE(p.merged_into_id, p.id)
           FROM launch.fleets f
           JOIN projects.projects p ON p.id = f.project_id
          WHERE f.fleet_uuid = p_fleet_uuid),
        (SELECT s.project_id
           FROM launch.fleets f
           JOIN launch.launches l ON l.run_id = f.run_id
           JOIN sessions.sessions s ON s.session_uuid = l.session_uuid
          WHERE f.fleet_uuid = p_fleet_uuid AND s.project_id IS NOT NULL
          ORDER BY l.created_at
          LIMIT 1))
$$;
