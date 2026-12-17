SELECT path, hash,
       CASE WHEN count(*) = 1 THEN min(place) ELSE count(*) || ' locations' END AS places
  FROM (
    SELECT d.relative_path AS path, r.content_hash AS hash, m.name || ':' || l.root_path AS place
      FROM projects.locations l
      JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
      JOIN memory.knowledge_sources s ON s.location_uuid = l.location_uuid AND s.name = 'instructions'
      JOIN memory.knowledge_documents d ON d.source_uuid = s.source_uuid AND d.deleted_at IS NULL
      JOIN memory.knowledge_revisions r ON r.id = d.current_revision
     WHERE l.project_id = $1 AND l.gone_at IS NULL
    UNION ALL
    SELECT c.kind || ' command', md5(c.command), left(c.command, 80)
      FROM projects.project_checks c WHERE c.project_id = $1
  ) f
 GROUP BY path, hash
 ORDER BY path, hash
 LIMIT 200
