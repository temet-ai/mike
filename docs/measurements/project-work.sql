\set ON_ERROR_STOP on
-- Lesson consolidation over one window (mike#799). Run it read-only against the capture database:
--   psql -X -v lo='2026-12-16 00:00+00' -v hi='2026-12-17 00:00+00' -f docs/measurements/project-work.sql
-- project-work-window.sql gives the first lo and hi for which every machine ran a build with this
-- change for 24 full hours, and no row until then. It knows a build by lesson_upkeep in the roles its
-- boot wrote, so a rollback, or more than 15 minutes down, starts that window again.
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '20s';
SET LOCAL lock_timeout = '2s';
SET LOCAL TIME ZONE 'UTC';
SELECT :'lo'::timestamptz AS window_start, :'hi'::timestamptz AS window_end, now() AS taken_at;

-- Each boot that ran in the window. Machines are numbered in the order of their ids, because the
-- output is posted in public. A machine is covered when every boot has the change, the first started
-- before the window, the last was alive at its end, and no two boots are more than 15 minutes apart.
WITH boots AS (
    SELECT machine_uuid, started_at, left(build_sha, 12) AS build,
           coalesce(stopped_at, heartbeat_at, started_at) AS ended_at,
           coalesce('lesson_upkeep' = ANY (known_roles), false) AS has_change,
           dense_rank() OVER (ORDER BY machine_uuid) AS machine
      FROM state.boots
     WHERE started_at < :'hi' AND coalesce(stopped_at, heartbeat_at, started_at) > :'lo'
), spaced AS (
    SELECT b.*, lag(ended_at) OVER (PARTITION BY machine_uuid ORDER BY started_at) AS previous_end
      FROM boots b
)
SELECT machine, count(*) AS boots, string_agg(build, ' ' ORDER BY started_at) AS builds,
       min(started_at) AS first_boot, max(ended_at) AS last_seen,
       bool_and(has_change) AND min(started_at) <= :'lo'
           AND max(ended_at) >= :'hi'::timestamptz - interval '10 minutes'
           AND coalesce(bool_and(started_at - previous_end <= interval '15 minutes')
                        FILTER (WHERE previous_end IS NOT NULL), true) AS covered
  FROM spaced
 GROUP BY machine ORDER BY machine;

-- Runs that recorded nothing. The target is 0 for each of these kinds.
SELECT k.code AS kind, count(r.id) AS runs,
       count(r.id) FILTER (WHERE NOT EXISTS (
           SELECT 1 FROM memory.consolidation_actions a WHERE a.run_id = r.id)) AS without_action
  FROM memory.consolidation_run_kinds k
  LEFT JOIN memory.consolidation_runs r
         ON r.run_kind_id = k.id AND r.started_at >= :'lo' AND r.started_at < :'hi'
 WHERE k.code IN ('session', 'nightly', 'gc')
 GROUP BY k.code ORDER BY k.code;

-- Promotions to daily, and those of a lesson that had been promoted before. The target is 0 repeats.
WITH promoted AS (
    SELECT a.lesson_uuid, a.created_at,
           row_number() OVER (PARTITION BY a.lesson_uuid ORDER BY a.created_at, a.id) AS nth
      FROM memory.consolidation_actions a
      JOIN memory.consolidation_action_kinds k
        ON k.id = a.action_kind_id AND k.code = 'promoted_to_daily'
      JOIN memory.consolidation_outcomes o ON o.id = a.outcome_id AND o.code = 'applied'
     WHERE a.created_at < :'hi'
)
SELECT count(*) AS promotions, count(DISTINCT lesson_uuid) AS lessons,
       count(*) FILTER (WHERE nth > 1) AS repeats
  FROM promoted WHERE created_at >= :'lo';

-- Installation upkeep, one run for each nightly hour. Every row must say 1; an hour without a run says 0. Before the migration there
-- is no such run, and the nightly runs of the window stand in for it.
SELECT EXISTS (SELECT 1 FROM information_schema.columns
                WHERE table_schema = 'memory' AND table_name = 'consolidation_runs'
                  AND column_name = 'cutoff') AS has_upkeep \gset
\if :has_upkeep
WITH hours AS (
    SELECT generate_series(min(cutoff), :'hi'::timestamptz - interval '1 second', interval '1 day') AS cutoff
      FROM memory.consolidation_runs
)
SELECT h.cutoff, count(r.id) AS upkeep_runs, min(s.code) AS status, min(r.started_at) AS started_at,
       min(r.finished_at) AS finished_at
  FROM hours h
  LEFT JOIN memory.consolidation_runs r ON r.cutoff = h.cutoff
  LEFT JOIN memory.consolidation_run_statuses s ON s.id = r.status_id
 WHERE h.cutoff >= :'lo'
 GROUP BY h.cutoff ORDER BY h.cutoff;
\else
SELECT r.started_at, s.code AS status, r.finished_at
  FROM memory.consolidation_runs r
  JOIN memory.consolidation_run_kinds k ON k.id = r.run_kind_id AND k.code = 'nightly'
  JOIN memory.consolidation_run_statuses s ON s.id = r.status_id
 WHERE r.started_at >= :'lo' AND r.started_at < :'hi'
 ORDER BY r.started_at;
\endif

-- Minutes from recording to the first promotion. A rewrite copies the created_at of the lesson it
-- replaces, so it is counted apart, from the time its shape finding was written. In the 30 days to
-- 17 December 2026: ordinary 5.0, 5.2 and 365 over 513, rewritten 2.6, 4.6 and 143 over 194.
WITH promoted AS (
    SELECT DISTINCT ON (a.lesson_id) a.lesson_id, a.created_at
      FROM memory.consolidation_actions a
      JOIN memory.consolidation_action_kinds k
        ON k.id = a.action_kind_id AND k.code = 'promoted_to_daily'
      JOIN memory.consolidation_outcomes o ON o.id = a.outcome_id AND o.code = 'applied'
     WHERE a.created_at < :'hi'
     ORDER BY a.lesson_id, a.created_at, a.id
), waits AS (
    SELECT coalesce(f.detail LIKE 'rewritten from lesson%', false) AS rewritten,
           EXTRACT(EPOCH FROM p.created_at
                   - CASE WHEN f.detail LIKE 'rewritten from lesson%'
                          THEN greatest(l.created_at, f.found_at) ELSE l.created_at END) / 60 AS minutes
      FROM promoted p
      JOIN memory.lessons l ON l.id = p.lesson_id
      LEFT JOIN memory.lesson_shape_findings f ON f.lesson_id = l.id
     WHERE p.created_at >= :'lo'
)
SELECT CASE WHEN rewritten THEN 'rewritten' ELSE 'ordinary' END AS lessons, count(*),
       round((percentile_cont(0.5) WITHIN GROUP (ORDER BY minutes))::numeric, 1) AS p50_minutes,
       round((percentile_cont(0.95) WITHIN GROUP (ORDER BY minutes))::numeric, 1) AS p95_minutes,
       round(max(minutes)::numeric, 1) AS longest_minutes
  FROM waits GROUP BY rewritten ORDER BY rewritten;

-- One lesson promoted in the window, followed to the sessions it was given to: the one that reached
-- most sessions after its promotion. No row means that no promoted lesson has reached a session yet.
WITH promoted AS (
    SELECT a.lesson_id, min(a.created_at) AS promoted_at
      FROM memory.consolidation_actions a
      JOIN memory.consolidation_action_kinds k
        ON k.id = a.action_kind_id AND k.code = 'promoted_to_daily'
      JOIN memory.consolidation_outcomes o ON o.id = a.outcome_id AND o.code = 'applied'
     WHERE a.created_at >= :'lo' AND a.created_at < :'hi'
     GROUP BY a.lesson_id
)
SELECT p.lesson_id, l.created_at AS recorded_at, p.promoted_at, min(i.supplied_at) AS first_given_at,
       count(DISTINCT i.session_id) AS sessions, min(s.session_uuid::text) AS one_session
  FROM promoted p
  JOIN memory.lessons l ON l.id = p.lesson_id
  JOIN memory.supplied_items i ON i.lesson_id = p.lesson_id AND i.supplied_at >= p.promoted_at
  JOIN sessions.sessions s ON s.id = i.session_id AND s.id IS DISTINCT FROM l.session_id
 GROUP BY p.lesson_id, l.created_at, p.promoted_at
 ORDER BY sessions DESC, p.lesson_id LIMIT 1;

-- What waits now, by purpose, and which projects are held back.
\if :has_upkeep
SELECT w.purpose, count(*) AS projects, count(*) FILTER (WHERE w.expires_at > now()) AS held,
       count(*) FILTER (WHERE w.attempts > 0) AS failing, count(*) FILTER (WHERE w.waits > 0) AS waiting,
       sum(jsonb_array_length(w.refused)) AS refused_lessons,
       sum(jsonb_array_length(w.unanswered)) AS unanswered_lessons
  FROM state.project_work w WHERE w.closed_at IS NULL
 GROUP BY w.purpose ORDER BY w.purpose;
\endif
COMMIT;
