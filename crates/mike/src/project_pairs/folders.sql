-- Every main folder that ever had a git remote, with each of its remotes and when mike first knew it. The
-- project is the one with this folder as its own path, also when it was merged into another one since. A name
-- that somebody gave a project later is left out: it was not there when the two were compared.
SELECT l.location_uuid,
       l.machine_uuid,
       own.project_uuid AS own_project,
       owner.project_uuid AS owner,
       l.root_path,
       CASE WHEN own.custom_name IS NULL THEN COALESCE(own.display_name, l.root_path)
            ELSE l.root_path END AS display_name,
       l.gone_at IS NOT NULL AS is_gone,
       every.origins,
       l.last_seen
  FROM projects.locations l
  JOIN projects.projects owner ON owner.id = l.project_id
  JOIN (SELECT o.location_uuid, jsonb_object_agg(o.remote, o.first_known_at) AS origins
          FROM projects.location_origins o
         GROUP BY o.location_uuid) every ON every.location_uuid = l.location_uuid
  LEFT JOIN projects.projects own ON own.project_path = l.root_path
 WHERE l.parent_location_uuid IS NULL
   AND owner.id IS DISTINCT FROM projects.sentinel_id()
 ORDER BY l.created_at, l.location_uuid
