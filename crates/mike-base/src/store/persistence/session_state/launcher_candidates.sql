WITH candidates AS (
    SELECT s.id, s.session_uuid, s.cwd, s.kind_rule
      FROM sessions.sessions s
     WHERE s.launcher IS NULL
       AND s.id < $2
       AND (s.kind_rule IN ('launch_seat', 'wright', 'ask_kit_cwd', 'stage_cwd', 'entrypoint_sdk',
                            'launch_plain', 'entrypoint_cli', 'flow')
            OR s.cwd LIKE '%/.temet%'
            OR s.cwd LIKE '%/.local/state/%'
            OR EXISTS (SELECT 1 FROM launch.launches l WHERE l.session_uuid = s.session_uuid)
            OR EXISTS (SELECT 1 FROM wright.investigations w WHERE w.session_uuid = s.session_uuid))
     ORDER BY s.id DESC
     LIMIT $1
)
SELECT c.id AS "id!",
       c.cwd AS "cwd?",
       c.kind_rule AS "kind_rule?",
       la.id AS "launch_id?",
       la.run_id AS "run_id?",
       la.seat AS "seat?",
       w.id AS "wright_run_id?",
       w.mode AS "wright_mode?"
  FROM candidates c
  LEFT JOIN wright.investigations w ON w.session_uuid = c.session_uuid
  LEFT JOIN LATERAL (
       SELECT l.id, l.run_id, l.seat
         FROM launch.launches l
        WHERE l.session_uuid = c.session_uuid
        ORDER BY l.created_at DESC, l.id DESC
        LIMIT 1
  ) la ON TRUE
 ORDER BY c.id DESC
