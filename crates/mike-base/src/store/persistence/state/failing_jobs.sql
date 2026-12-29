SELECT job.name AS job_name, w.worker, w.machine_uuid AS on_machine, run.id AS run_id,
       run.machine_uuid AS run_machine, run.failing, run.output_tail,
       kept.id AS report_run_id, kept.finished_at AS report_finished_at, kept.path AS report_path
  FROM state.workers w
 CROSS JOIN LATERAL (SELECT substr(w.worker, length('scheduled_job:') + 1) AS name) job
 CROSS JOIN LATERAL (
       SELECT r.id, r.machine_uuid, r.failing, r.output_tail
         FROM jobs.runs r
        WHERE r.job_name = job.name
          AND (w.role IS NOT NULL OR r.machine_uuid = w.machine_uuid)
        ORDER BY r.started_at DESC
        LIMIT 1) run
  LEFT JOIN LATERAL (
       SELECT r.id, r.finished_at, p.path
         FROM jobs.runs r
         JOIN jobs.run_reports p ON p.run_id = r.id
        WHERE r.job_name = job.name
          AND (w.role IS NOT NULL OR r.machine_uuid = w.machine_uuid)
          AND r.started_at >= (run.failing ->> 'first_at')::timestamptz
        ORDER BY r.started_at DESC
        LIMIT 1) kept ON true
 WHERE w.worker LIKE 'scheduled\_job:%'
   AND w.last_outcome IS DISTINCT FROM 'declined'
   AND (w.last_skip IS NULL
        OR w.last_skip NOT IN ('disabled_setting', 'toggle_off', 'no_checkout', 'script_dir_missing'))
   AND run.failing -> 'raised' IS NOT NULL
 ORDER BY job.name, run.machine_uuid, w.machine_uuid
