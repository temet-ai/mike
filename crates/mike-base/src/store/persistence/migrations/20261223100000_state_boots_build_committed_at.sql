-- #687: each boot records its build's commit time (HEAD's commit time on a clean build). A dirty
-- tree, a dev-build or mbx-build identity, or a build from before #687 records NULL: unranked.
SET LOCAL lock_timeout = '5s';

ALTER TABLE state.boots ADD COLUMN IF NOT EXISTS build_committed_at timestamptz;
