SELECT l.root_path
  FROM projects.locations l
 WHERE l.origin_url = 'github.com/temet-ai/mike'
   AND l.gone_at IS NULL
   AND l.parent_location_uuid IS NULL
 ORDER BY l.last_seen DESC, l.root_path
