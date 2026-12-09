WITH candidates AS (
    SELECT s.id, s.session_uuid, s.cwd
      FROM sessions.sessions s
     WHERE (s.kind IS NULL OR s.kind_rule = 'none')
       AND (s.kind IS NULL
            OR EXISTS (
                SELECT 1
                  FROM memory.turn_facts tf
                 WHERE tf.session_id = s.id
                   AND tf.session_class_rule <> 'none'
                   AND tf.session_class IN ('operator', 'synthetic', 'fleet_seat', 'template',
                                            'workflow', 'subagent')))
     ORDER BY s.id
     LIMIT $1
)
SELECT c.id AS "id!",
       c.cwd AS "cwd?",
       la.id IS NOT NULL AS "launched!",
       la.run_id AS "run_id?",
       la.seat AS "seat?",
       la.template_id AS "template_id?",
       EXISTS (SELECT 1 FROM wright.investigations w WHERE w.session_uuid = c.session_uuid)
           AS "wright!",
       cls.session_class AS "legacy_class?"
  FROM candidates c
  LEFT JOIN LATERAL (
       SELECT l.id, l.run_id, l.seat, l.template_id
         FROM launch.launches l
        WHERE l.session_uuid = c.session_uuid
        ORDER BY l.created_at DESC, l.id DESC
        LIMIT 1
  ) la ON TRUE
  LEFT JOIN LATERAL (
       SELECT tf.session_class
         FROM memory.turn_facts tf
        WHERE tf.session_id = c.id
          AND tf.session_class_rule <> 'none'
          AND tf.session_class IN ('operator', 'synthetic', 'fleet_seat', 'template',
                                   'workflow', 'subagent')
        ORDER BY tf.operator_turn_id DESC
        LIMIT 1
  ) cls ON TRUE
 ORDER BY c.id
