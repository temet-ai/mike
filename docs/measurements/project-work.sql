\set ON_ERROR_STOP on
-- Lesson consolidation (mike#799) and the projects' lesson reviews (mike#800) over one window. Run it read-only against the capture database:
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
-- hours is how long it ran between lo and hi, all its boots together.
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
       round((extract(epoch FROM sum(least(ended_at, :'hi') - greatest(started_at, :'lo'))) / 3600)::numeric, 1) AS hours,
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
-- Reviews of the projects' lessons (mike#800). The window is the same lo and hi.
SELECT EXISTS (SELECT 1 FROM information_schema.columns
                WHERE table_schema = 'state' AND table_name = 'actor_checkpoints'
                  AND column_name = 'project_work_id') AS has_reviews \gset
\if :has_reviews
-- Accepted reviews by project, what they decided, and how long the oldest verdict has waited. Projects
-- are numbered, because the output is posted in public. The target for same_request is 0.
WITH work AS (
    SELECT w.id, w.project_id, w.due_at, w.last_error, row_number() OVER (ORDER BY w.id) AS project
      FROM state.project_work w WHERE w.purpose = 'memory_review'
), versions AS (
    SELECT c.project_work_id, c.version, c.body,
           count(*) OVER (PARTITION BY c.project_work_id, c.body ->> 'request_sha') AS same
      FROM state.actor_checkpoints c
     WHERE c.project_work_id IS NOT NULL AND c.created_at >= :'lo' AND c.created_at < :'hi'
), decided AS (
    SELECT v.project_work_id, count(*) FILTER (WHERE e ->> 'd' = 'keep') AS kept,
           count(*) FILTER (WHERE e ->> 'd' = 'watch') AS watched,
           count(*) FILTER (WHERE e ->> 'd' = 'reword') AS reworded
      FROM versions v CROSS JOIN LATERAL jsonb_array_elements(v.body -> 'lessons') AS e
     WHERE (e ->> 'v')::int = v.version
     GROUP BY v.project_work_id
), waiting AS (
    SELECT q.project_id, count(*) AS verdicts, min(q.judged_at) AS oldest
      FROM state.project_verdicts_waiting q GROUP BY q.project_id
), reviews AS (
    SELECT project_work_id, count(*) AS reviews, count(*) FILTER (WHERE same > 1) AS same_request,
           max(char_length(body::text)) AS longest_body
      FROM versions GROUP BY project_work_id
)
SELECT w.project, coalesce(r.reviews, 0) AS reviews, coalesce(r.same_request, 0) AS same_request,
       r.longest_body, d.kept, d.watched, d.reworded, coalesce(n.verdicts, 0) AS verdicts_waiting,
       round((extract(epoch FROM now() - n.oldest) / 3600)::numeric, 1) AS oldest_hours,
       w.last_error IS NOT NULL AS failing
  FROM work w
  LEFT JOIN reviews r ON r.project_work_id = w.id
  LEFT JOIN decided d ON d.project_work_id = w.id
  LEFT JOIN waiting n ON n.project_id = w.project_id
 ORDER BY reviews DESC, w.project;

-- The calls: tokens, 95th percentile time and the cost where one was recorded.
SELECT c.model, c.outcome, count(*) AS calls, round(avg(c.prompt_tokens)) AS input_tokens,
       round(avg(c.completion_tokens)) AS output_tokens, sum(c.prompt_tokens) AS all_input_tokens,
       round((percentile_cont(0.95) WITHIN GROUP (ORDER BY c.latency_ms) / 1000)::numeric, 1) AS p95_seconds,
       round(sum(c.cost_usd)::numeric, 4) AS cost_usd, count(*) FILTER (WHERE c.cost_usd IS NULL) AS without_cost
  FROM llm.calls c
 WHERE c.actor = 'project_review' AND c.created_at >= :'lo' AND c.created_at < :'hi'
 GROUP BY c.model, c.outcome ORDER BY c.model, c.outcome;
\endif

-- How often a lesson that met the rewording rule at lo went to its own project's sessions between lo
-- and hi, beside every other lesson. The rule reads the verdicts of the 14 days before lo, on lessons
-- in use at lo and not written by the operator. A lesson counts as reworded when a project review
-- replaced it before hi. The 5,025 times for 69 lessons read on 16 December 2026 covered 14 days, by a
-- query that left out every lesson archived since, so compare windows of equal length instead.
WITH judged AS (
    SELECT i.lesson_id, i.session_id, bool_or(coalesce(v.hand_verdict, v.verdict) = 'used') AS used
      FROM memory.supplied_item_verdicts v
      JOIN memory.supplied_items i ON i.id = v.supplied_item_id
      JOIN memory.lessons l ON l.id = i.lesson_id
       AND coalesce(l.archived_at, 'infinity') >= :'lo' AND coalesce(l.retired_at, 'infinity') >= :'lo'
      JOIN memory.lesson_sources o ON o.id = l.source_id AND o.code <> 'operator'
      JOIN sessions.sessions s ON s.id = i.session_id AND s.project_id = l.project_id
     WHERE v.judged_at >= :'lo'::timestamptz - interval '14 days' AND v.judged_at < :'lo'
     GROUP BY i.lesson_id, i.session_id
), weak AS (
    SELECT j.lesson_id, EXISTS (SELECT 1 FROM memory.lesson_relations r
                                 WHERE r.to_lesson_id = j.lesson_id AND r.decided_by = 'project_review'
                                   AND r.decided_at < :'hi') AS reworded
      FROM judged j GROUP BY j.lesson_id
    HAVING count(*) >= 10 AND count(*) FILTER (WHERE used) * 10 <= count(*)
), given AS (
    SELECT i.lesson_id, i.session_id
      FROM memory.supplied_items i
      JOIN memory.lessons l ON l.id = i.lesson_id
      JOIN sessions.sessions s ON s.id = i.session_id AND s.project_id = l.project_id
     WHERE i.supplied_at >= :'lo' AND i.supplied_at < :'hi'
)
SELECT CASE WHEN w.reworded THEN 'little used, reworded by a review'
            WHEN w.reworded IS FALSE THEN 'little used, not reworded' ELSE 'every other lesson' END AS lessons,
       count(DISTINCT coalesce(w.lesson_id, g.lesson_id)) AS count, count(g.session_id) AS times_given,
       count(DISTINCT g.session_id) AS sessions
  FROM weak w FULL JOIN given g USING (lesson_id)
 GROUP BY w.reworded ORDER BY 1;

-- Every rewording a project review decided before hi, whatever lo is: how many of the new texts were
-- given to a session and judged, in how many sessions, and in how many of those they were used. The
-- target is the rewording rule itself: a miss is 10 judged sessions or more with 10% of them or fewer used.
-- The last two columns count only what was given between lo and hi, and judged before hi. For mike#997,
-- lo is its deploy and hi is seven days later.
WITH reworded AS (
    SELECT from_lesson_id AS new FROM memory.lesson_relations
     WHERE decided_by = 'project_review' AND decided_at < :'hi'
), judged AS (
    SELECT w.new, i.session_id, bool_or(coalesce(v.hand_verdict, v.verdict) = 'used') AS used,
           bool_or(i.supplied_at >= :'lo') AS given_in_window,
           bool_or(i.supplied_at >= :'lo' AND coalesce(v.hand_verdict, v.verdict) = 'used') AS used_in_window
      FROM reworded w
      JOIN memory.supplied_items i ON i.lesson_id = w.new
      JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id AND v.judged_at < :'hi'
     GROUP BY w.new, i.session_id
)
SELECT (SELECT count(*) FROM reworded) AS rewordings,
       (SELECT count(DISTINCT i.lesson_id) FROM reworded w JOIN memory.supplied_items i
          ON i.lesson_id = w.new AND i.supplied_at < :'hi') AS given,
       count(DISTINCT new) AS judged, count(*) AS judged_sessions, count(*) FILTER (WHERE used) AS used_in,
       count(*) FILTER (WHERE given_in_window) AS judged_of_window,
       count(*) FILTER (WHERE used_in_window) AS used_of_window
  FROM judged;

-- One rewording followed to a session that was given the new text and that session's verdict: the one
-- whose new text reached most sessions. No row means that no reworded text has been judged yet.
WITH reworded AS (
    SELECT r.to_lesson_id AS old, r.from_lesson_id AS new, r.decided_at
      FROM memory.lesson_relations r
     WHERE r.decided_by = 'project_review' AND r.decided_at >= :'lo' AND r.decided_at < :'hi'
)
SELECT w.old AS old_lesson, w.new AS new_lesson, w.decided_at, count(DISTINCT i.session_id) AS sessions_judged,
       count(DISTINCT i.session_id) FILTER (WHERE coalesce(v.hand_verdict, v.verdict) = 'used') AS used_in,
       (array_agg(s.session_uuid ORDER BY v.judged_at))[1] AS first_session,
       (array_agg(coalesce(v.hand_verdict, v.verdict) ORDER BY v.judged_at))[1] AS its_verdict,
       (array_agg(v.judged_at ORDER BY v.judged_at))[1] AS judged_at
  FROM reworded w
  JOIN memory.supplied_items i ON i.lesson_id = w.new
  JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  JOIN sessions.sessions s ON s.id = i.session_id
 GROUP BY w.old, w.new, w.decided_at
 ORDER BY sessions_judged DESC, w.new LIMIT 1;
COMMIT;
