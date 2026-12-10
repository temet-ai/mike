SELECT NOT EXISTS (SELECT 1 FROM steering.threshold_pass_runs WHERE rollup_id = 322 AND outcome <> 'error') AS open
