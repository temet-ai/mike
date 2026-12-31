\set ON_ERROR_STOP on
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '30s';
SET LOCAL lock_timeout = '2s';
SET LOCAL TIME ZONE 'UTC';
-- What keeps failing the same way, worked out from the raw rows of jobs.runs and read from
-- state.workers, to compare with the job_failing and worker_failing notices of a running mike:
--   curl -s localhost:9989/api/health | jq '.state.notices[] | select(.id | test("_failing$")) | .detail'
-- The job half does its own matching and does not read jobs.runs.failing. A reason that failed three
-- times in a row, an hour or more apart, at any time since the job's last good run is listed.
WITH here AS (
    SELECT w.machine_uuid, m.name AS machine, w.worker, w.role, w.failing, w.last_finished_at,
           w.last_outcome, w.last_skip
      FROM state.workers w
      JOIN state.mike_now m USING (machine_uuid)
     WHERE m.up AND w.worker = ANY (m.expected_workers)
       AND w.last_outcome IS DISTINCT FROM 'declined'
       AND COALESCE(w.last_skip, '') NOT IN
           ('disabled_setting', 'toggle_off', 'no_checkout', 'script_dir_missing')
), jobs_here AS (
    SELECT DISTINCT substr(worker, 15) AS job, CASE WHEN role IS NULL THEN machine_uuid END AS scope
      FROM here WHERE worker LIKE 'scheduled\_job:%'
), since_good AS (
    SELECT j.job, j.scope, r.*
      FROM jobs_here j
      JOIN jobs.runs r ON r.job_name = j.job AND (j.scope IS NULL OR r.machine_uuid = j.scope)
     WHERE NOT EXISTS (SELECT 1 FROM jobs.runs good
                        WHERE good.job_name = j.job AND good.result_kind = 'succeeded'
                          AND (j.scope IS NULL OR good.machine_uuid = j.scope)
                          AND good.started_at >= r.started_at)
       AND COALESCE(r.result_detail, '') NOT LIKE '%database schema does not match this binary%'
), numbered AS (
    SELECT *, row_number() OVER (PARTITION BY job, scope ORDER BY started_at) AS run_no,
           first_value(machine_uuid) OVER (PARTITION BY job, scope ORDER BY started_at DESC) AS latest_on
      FROM since_good
), printed AS (
    SELECT n.job, n.scope, n.run_no, n.started_at, n.latest_on, n.result_kind, n.exit_code,
           n.result_detail, btrim(l.line) AS line, l.line_no,
           bool_or(l.line LIKE '%FAILED %') OVER run AS has_marked,
           max(l.line_no) FILTER (WHERE btrim(l.line) LIKE 'Error:%') OVER run AS error_line,
           max(l.line_no) FILTER (WHERE btrim(l.line) <> '') OVER run AS last_line
      FROM numbered n
     CROSS JOIN LATERAL string_to_table(n.output_tail, E'\n') WITH ORDINALITY l(line, line_no)
     WHERE btrim(l.line) NOT LIKE 'full report:%'
    WINDOW run AS (PARTITION BY n.job, n.scope, n.run_no)
), reasons AS (
    SELECT job, scope, run_no, started_at, latest_on, result_kind, exit_code, line
      FROM printed
     WHERE line <> ''
       AND (result_kind = 'alarmed'
            OR (result_kind = 'exited'
                AND CASE WHEN has_marked THEN line LIKE '%FAILED %'
                         ELSE line_no = COALESCE(error_line, last_line) END))
    UNION ALL
    SELECT job, scope, run_no, started_at, latest_on, result_kind, exit_code,
           COALESCE(result_detail, result_kind)
      FROM numbered WHERE result_kind IN ('timed_out', 'signalled', 'unrunnable')
), compared AS (
    SELECT DISTINCT ON (job, scope, run_no, key) *
      FROM (SELECT *, concat_ws(' ', result_kind, exit_code,
                   regexp_replace(regexp_replace(line,
                       '\m[0-9]{1,2} (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]*( [0-9]{4})?\M', '#', 'g'),
                       '(^|[\s(=:,"\[])[0-9][0-9.,:]*(ms|s|m|h|d|k|M)?(?=$|[\s)%,;:"\]])', '\1#', 'g')) AS key
              FROM reasons) r
), rows_in_a_row AS (
    SELECT job, scope, latest_on, key, line, started_at,
           run_no - row_number() OVER (PARTITION BY job, scope, key ORDER BY run_no) AS island
      FROM compared
), repeated AS (
    SELECT job, latest_on, key, island, count(*) AS times, min(started_at) AS since,
           (array_agg(line ORDER BY started_at DESC))[1] AS reason
      FROM rows_in_a_row
     GROUP BY job, scope, latest_on, key, island
    HAVING count(*) >= 3 AND max(started_at) - min(started_at) >= interval '1 hour'
), workers AS (
    SELECT h.worker, h.machine, r ->> 'text' AS reason, (r ->> 'times')::int AS times,
           (r ->> 'since')::timestamptz AS since
      FROM here h
     CROSS JOIN LATERAL jsonb_each(h.failing) kind(name, held)
     CROSS JOIN LATERAL jsonb_array_elements(kind.held -> 'raised') r
     WHERE h.worker NOT LIKE 'scheduled\_job:%'
       AND (h.role IS NULL
            OR h.last_finished_at = (SELECT max(o.last_finished_at) FROM state.workers o
                                      WHERE o.worker = h.worker))
), found AS (
    SELECT 'job' AS kind, r.job AS name, COALESCE(m.name, r.latest_on::text) AS machine, r.times,
           r.since, r.reason
      FROM repeated r LEFT JOIN projects.machines m ON m.machine_uuid = r.latest_on
    UNION ALL
    SELECT 'worker', worker, machine, times, since, reason FROM workers
)
SELECT kind, name, machine, max(times) AS most_in_a_row, min(since) AS since, count(*) AS reasons,
       (array_agg(reason ORDER BY times DESC))[1] AS most_repeated
  FROM found GROUP BY kind, name, machine ORDER BY kind, name, machine;
ROLLBACK;
