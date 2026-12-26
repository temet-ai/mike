-- "in_progress" and "unknown" change nothing: the verdict of the full judge stays. So no fitted model answers
-- them. Without a cut-off such an answer is left to today's model.
SET LOCAL lock_timeout = '10s';

UPDATE decisions.learning_policies
   SET cutoffs = '{"success": 0.5, "partial": 0.5, "failure": 0.5}'
 WHERE point = 'session_judge'
   AND axis = 'outcome';
