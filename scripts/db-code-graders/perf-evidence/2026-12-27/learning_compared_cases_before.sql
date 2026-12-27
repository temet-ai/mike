SELECT train_ids || calibration_ids || test_ids
   FROM decisions.learning_runs
  WHERE point = 'turn_judge' AND variant = 'turn_judge_stop_v1' AND axis = 'shipment_happened'
  ORDER BY id DESC
  LIMIT 1;
