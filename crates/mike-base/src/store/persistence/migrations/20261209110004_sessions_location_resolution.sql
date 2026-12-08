-- Project state (#627): an automatic placement is recorded as 'location', not 'operator',
-- so only an operator's own assignment blocks re-placement. No row is rewritten here.
ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_project_resolution_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_project_resolution_check
    CHECK (project_resolution = ANY (ARRAY['unresolved', 'git', 'operator', 'location']));
