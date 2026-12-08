-- #630: the one reader of a session's place: its machine, location and project.
CREATE OR REPLACE VIEW sessions.session_places AS
SELECT s.id AS session_id,
       s.session_uuid,
       s.machine_uuid,
       m.name AS machine_name,
       s.location_uuid,
       l.root_path,
       s.project_id,
       p.project_uuid,
       s.project_resolution
  FROM sessions.sessions s
  JOIN projects.projects p ON p.id = s.project_id
  LEFT JOIN projects.locations l ON l.location_uuid = s.location_uuid
  LEFT JOIN projects.machines m ON m.machine_uuid = s.machine_uuid;
