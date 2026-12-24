UPDATE eval.alarms a
   SET cleared_at = now()
 WHERE a.kind = 'steer_question_demoted'
   AND a.cleared_at IS NULL
   AND NOT EXISTS (
       SELECT 1
         FROM steering.steerers s
        WHERE a.subject = 'steerer/' || s.name
          AND NOT s.enabled
          AND s.deleted_at IS NULL)
RETURNING a.subject
