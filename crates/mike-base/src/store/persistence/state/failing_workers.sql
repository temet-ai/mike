SELECT w.worker, w.machine_uuid, w.failing
  FROM state.workers w
 WHERE w.failing <> '{}'::jsonb
   AND w.worker NOT LIKE 'scheduled\_job:%'
   AND w.last_outcome IS DISTINCT FROM 'declined'
   AND (w.last_skip IS NULL OR w.last_skip NOT IN ('disabled_setting', 'toggle_off'))
   AND (w.role IS NULL
        OR NOT EXISTS (SELECT 1 FROM state.workers other
                        WHERE other.worker = w.worker
                          AND other.last_finished_at > w.last_finished_at))
 ORDER BY w.worker, w.machine_uuid
