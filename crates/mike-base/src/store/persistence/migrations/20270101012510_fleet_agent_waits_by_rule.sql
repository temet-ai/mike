-- #718: a rule now lets a seat stop while an agent of its own runs that its open report depends on. The model is
-- not asked about such a stop any more, so the end of that agent no longer teaches it. It checks the rule afterwards.
SET LOCAL lock_timeout = '10s';

UPDATE decisions.learning_sources
   SET role = 'review',
       reason = 'A rule lets a seat stop while its own agent runs, so the model is not asked about these stops. This shows afterwards whether the end of the agent was what the seat went on with.'
 WHERE point = 'fleet_stop_check'
   AND source = 'fleet_stop_own_work_v1';
