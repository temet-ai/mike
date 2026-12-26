SELECT p.id,
       p.project_uuid,
       p.project_path,
       p.display_name,
       p.last_seen,
       coalesce(array_agg(DISTINCT l.origin_url) FILTER (WHERE l.origin_url IS NOT NULL), '{}') AS origin_urls
  FROM projects.projects p
  LEFT JOIN projects.locations l ON l.project_id = p.id
 WHERE (p.id = $1 OR p.project_uuid = $2)
   AND p.merged_into_id IS NULL
   AND p.id IS DISTINCT FROM projects.sentinel_id()
 GROUP BY p.id
