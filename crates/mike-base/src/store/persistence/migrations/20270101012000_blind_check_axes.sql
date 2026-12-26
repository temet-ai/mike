-- Only a question with a blind_check row is drawn. Whether a thread is parked cannot be read from the facts
-- mike has: 0.53 over unseen threads, where 0.5 is chance. No answer to it is asked for.
SET LOCAL lock_timeout = '10s';

UPDATE decisions.learning_sources
   SET axis = 'finished'
 WHERE point = 'thread_status'
   AND axis = '*'
   AND source IN ('blind_check', 'blind_check_hard');
