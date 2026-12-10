-- #721: no code calls runtime.session_activity() since #626's second change; readers use the view
-- sessions.session_lifecycle.
SET LOCAL lock_timeout = '2s';

DROP FUNCTION IF EXISTS runtime.session_activity(bigint);
