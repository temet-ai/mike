WITH f AS (
    INSERT INTO launch.fleets (slug, project_id, location_uuid, definition, missing, created_by)
    VALUES ($1, $2, $3, $4, $5, $6)
    RETURNING id, fleet_uuid, slug, project_id, location_uuid, state, definition, missing, run_id,
          start_report, created_by, created_at, updated_at, ready_at, started_at, finished_at
)
SELECT f.id AS "id!", f.fleet_uuid AS "fleet_uuid!", f.slug AS "slug!",
       COALESCE(l.root_path, p.project_path, '') AS "display_path!",
       f.project_id, f.location_uuid, f.state AS "state!", f.definition AS "definition!",
       f.missing AS "missing!", f.run_id, f.start_report, f.created_by,
       f.created_at AS "created_at!", f.updated_at AS "updated_at!", f.ready_at, f.started_at,
       f.finished_at
  FROM f
  LEFT JOIN projects.locations l ON l.location_uuid = f.location_uuid
  LEFT JOIN projects.projects p ON p.id = f.project_id
