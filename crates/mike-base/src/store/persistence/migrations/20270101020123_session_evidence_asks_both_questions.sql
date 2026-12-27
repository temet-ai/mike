-- #718: what is learned about a finished session is compared with the call mike really makes.
--
-- Mike asks about the outcome and the quality of a session in one call, and drops or caps the quality by the
-- outcome and by what the session left open. Version 1 of these four sources kept one of the two questions, so
-- today's model could be given a quality that mike would never have stored.
--
-- Version 2 keeps both questions and names the one its label is about. The events and the labels are the same.
-- No example of version 1 counts any more: the next hourly pass reads the last 45 days again. A source that was
-- cleared for the live test stays cleared.
SET LOCAL lock_timeout = '5s';

UPDATE decisions.learning_sources
   SET version = 2,
       measured_outcome_version = CASE WHEN measured_outcome_version = version THEN 2 END
 WHERE point = 'session_judge'
   AND version = 1
   AND (axis, source) IN (
       ('outcome', 'session_went_on_alone_v1'),
       ('outcome', 'operator_on_return_v1'),
       ('quality', 'operator_scored_session_v1'),
       ('quality', 'operator_named_share_v1')
   );
