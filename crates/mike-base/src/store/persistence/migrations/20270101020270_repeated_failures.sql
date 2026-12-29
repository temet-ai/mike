-- What keeps failing the same way (crates/mike-base/src/mike_state/failing.rs).
--
-- state.workers holds only a worker's latest pass, so a good pass of one kind used to remove the
-- failure of the other. failing keeps one entry for each kind of pass that has not ended well since:
-- 'event', and 'scheduled' (a pass on its schedule or asked for by hand).
--
-- jobs.runs.failing is the same record for a job, as it stood after the run. It is null on a row an
-- older build wrote; mike works it out from the earlier rows when it starts.
--
-- jobs.run_reports keeps the report a run that did not end well wrote, because the next run
-- rewrites the file and another machine cannot read it.
SET LOCAL lock_timeout = '5s';

ALTER TABLE state.workers ADD COLUMN failing jsonb NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE jobs.runs ADD COLUMN failing jsonb;

CREATE TABLE jobs.run_reports (
    run_id bigint PRIMARY KEY REFERENCES jobs.runs (id) ON DELETE CASCADE,
    path   text   NOT NULL CHECK (btrim(path) <> ''),
    body   text   NOT NULL
);

COMMENT ON COLUMN state.workers.failing IS
    'The failures of each kind of pass (event, scheduled) since that kind last ended well: '
    'first_at, last_at, latest (the reasons of the latest failure with how often in a row) and '
    'raised (the reasons that repeated often enough for a notice). {} when nothing fails.';
COMMENT ON COLUMN jobs.runs.failing IS
    'The job''s failures since its last good run, as they stood after this run; the same fields as '
    'one entry of state.workers.failing. {} after a good run, null on a row of an older build.';
COMMENT ON TABLE jobs.run_reports IS
    'The report file a run that did not end well wrote, as it was when the run ended.';
