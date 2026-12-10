-- Project state, stage B (#663): 'operator' is only ever an operator's own assignment. Older
-- binaries stamped 'operator' on automatic placements that carry a location; every such row
-- becomes 'location', so projects.session_is_automatic can read the resolution alone.
SET LOCAL lock_timeout = '5s';

UPDATE sessions.sessions
   SET project_resolution = 'location'
 WHERE project_resolution = 'operator' AND location_uuid IS NOT NULL;
