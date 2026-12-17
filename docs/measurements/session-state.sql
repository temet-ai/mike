\set ON_ERROR_STOP on
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '5s';
SET LOCAL lock_timeout = '2s';
SET LOCAL TIME ZONE 'UTC';
-- The 24 hours end at hi: now, or the time given with -v hi='2026-12-16 23:32+00'.
\if :{?hi}
\else
SELECT now() AS hi \gset
\endif
SELECT :'hi'::timestamptz - interval '24 hours' AS lo, :'hi'::timestamptz AS hi \gset
-- Migration 20261231210600 (mike#775) added what some breakdowns need. Without it they say so.
SELECT EXISTS (SELECT 1 FROM information_schema.columns
                WHERE table_schema = 'state' AND table_name = 'session_inputs' AND column_name = 'refusals')
       AND to_regclass('state.allowance_claims') IS NOT NULL AS keeps_answers \gset
-- The figures of the verifier's saved assessment (mike#779) can run over a longer time, with -v since=...
\if :{?since}
\else
SELECT :'lo'::timestamptz AS since \gset
\endif
SELECT to_regclass('state.actor_checkpoints') IS NOT NULL AS keeps_assessments \gset
SELECT :'lo'::timestamptz AS window_start, :'hi'::timestamptz AS window_end, current_user;
SELECT left(build_sha, 9) AS build, count(DISTINCT machine_uuid) AS fresh_machines
FROM state.boots
WHERE stopped_at IS NULL AND heartbeat_at >= now() - interval '180 seconds'
GROUP BY 1;

-- Whether each machine ran a build with that migration throughout the window. Every machine that ran
-- mike in the two weeks before hi is listed, so one that is missing or has stopped shows as not
-- qualifying. A boot lasts until the next one starts, so a rollback shows. A boot keeps only its last
-- heartbeat, so a machine that slept shows as clock hours without work. A machine qualifies when every
-- column is true. Machines are numbered in the order of their ids, because the output is posted in public.
WITH expected AS (
    SELECT DISTINCT machine_uuid FROM state.boots
     WHERE started_at < :'hi' AND heartbeat_at > :'hi'::timestamptz - interval '14 days'
), boots AS (
    SELECT b.*, lead(b.started_at) OVER (PARTITION BY b.machine_uuid ORDER BY b.started_at, b.id) AS next_at
      FROM state.boots b JOIN expected USING (machine_uuid)
), covered AS (
    SELECT machine_uuid,
           bool_and(coalesce(migration_version >= 20261231210600 AND build_committed_at IS NOT NULL, false)) AS has_fix,
           min(started_at) <= :'lo' AS from_the_start,
           max(heartbeat_at) >= :'hi'::timestamptz - interval '180 seconds' AS to_the_end,
           coalesce(bool_and(next_at - coalesce(stopped_at, heartbeat_at) <= interval '10 minutes')
                    FILTER (WHERE next_at <= :'hi'), true) AS no_gap,
           string_agg(DISTINCT left(build_sha, 12), ' ') AS builds
      FROM boots
     WHERE started_at < :'hi' AND coalesce(next_at, 'infinity') > :'lo'
     GROUP BY machine_uuid
), worked AS (
    SELECT h.machine_uuid, count(DISTINCT h.hour) = 24 AS every_hour
      FROM state.worker_hours h
     WHERE h.hour >= date_trunc('hour', :'lo'::timestamptz) AND h.hour + interval '1 hour' <= :'hi'
       AND h.runs + h.skips + h.failures > 0
     GROUP BY h.machine_uuid
)
SELECT row_number() OVER (ORDER BY e.machine_uuid) AS machine,
       coalesce(has_fix AND from_the_start AND to_the_end AND no_gap AND every_hour, false) AS qualifies,
       has_fix, from_the_start, to_the_end, no_gap, every_hour, builds
  FROM expected e LEFT JOIN covered USING (machine_uuid) LEFT JOIN worked USING (machine_uuid)
 ORDER BY 1;

-- A decision record describes the actual prompt at dispatch. Session kind can change later.
SELECT state #>> '{facts,client}' AS recorded_client, outcome, count(*) AS calls
FROM decisions.records
WHERE point = 'text_origin' AND created_at >= :'lo' AND created_at < :'hi'
GROUP BY 1, 2 ORDER BY 1, 2;

-- Measure successful Jev calls and repeats independently of verdict persistence and fallback calls.
WITH decisions AS (
    SELECT composed #>> '{verdict,item_id}' AS item, question_set,
           md5(state::text) AS evidence, md5(questions::text) AS prompts,
           composed #>> '{verdict,unsure}' = 'true' AS unsure, applied
    FROM decisions.records
    WHERE point = 'supply_verdict' AND outcome = 'ok'
      AND created_at >= :'lo' AND created_at < :'hi'
), groups AS (
    SELECT item, question_set, evidence, prompts, count(*) AS calls,
           count(*) FILTER (WHERE unsure) AS unsure_calls,
           count(*) FILTER (WHERE applied = 'labelled') AS labelled
    FROM decisions GROUP BY 1, 2, 3, 4
)
SELECT sum(calls) AS successful, sum(labelled) AS labelled, sum(unsure_calls) AS unsure,
       count(DISTINCT item) AS distinct_items,
       coalesce(sum(calls - 1) FILTER (WHERE item IS NOT NULL), 0) AS extra_identical,
       coalesce(sum(calls) FILTER (WHERE item IS NULL), 0) AS missing_item
FROM groups;

SELECT actor, outcome, count(*) AS calls, sum(cost_usd) AS known_usd,
       count(*) FILTER (WHERE cost_usd IS NULL) AS missing_cost
FROM llm.calls
WHERE actor IN ('supply_verdict', 'supply_verdict_history', 'turn_judge', 'roster_side_call')
  AND created_at >= :'lo' AND created_at < :'hi'
GROUP BY 1, 2 ORDER BY 1, 2;

SELECT value->>'purpose' AS purpose, value->>'outcome' AS outcome, count(*) AS retained,
       max((value->>'failures')::int) AS max_failures
FROM state.session_memos
WHERE kind = 'verdict_deferred' AND (expires_at IS NULL OR expires_at > now())
GROUP BY 1, 2 ORDER BY 1, 2;

-- Backlog includes unresolved judgments and inactive subjects. It is not a due-work count.
SELECT s.kind, i.item_kind, count(*) AS unjudged_over_one_day
FROM memory.supplied_items i
JOIN sessions.sessions s ON s.id = i.session_id
LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
WHERE i.supplied_at >= now() - interval '14 days' AND i.supplied_at < :'lo'
  AND i.item_kind IN ('lesson', 'card') AND s.kind IN ('interactive', 'stage', 'fleet_seat')
  AND v.supplied_item_id IS NULL
GROUP BY 1, 2 ORDER BY 1, 2;

SELECT w.actor_kind, w.purpose, i.result, count(*) AS completed_inputs,
       count(DISTINCT w.session_id) AS subjects,
       count(*) FILTER (WHERE i.settings_version IS NULL) AS missing_version,
       percentile_cont(ARRAY[0.95,0.99]) WITHIN GROUP
           (ORDER BY extract(epoch FROM i.completed_at - i.changed_at)) AS seconds_p95_p99
FROM state.session_inputs i JOIN state.session_work w ON w.id = i.work_id
WHERE i.completed_at >= :'lo' AND i.completed_at < :'hi'
GROUP BY 1, 2, 3 ORDER BY 1, 2, 3;

-- Seconds from a change to its result. A quiet deadline waits on purpose and has its own row. Inputs
-- that were replaced, skipped by a policy or ended without a turn are left out.
SELECT w.actor_kind AS actor,
       CASE i.event WHEN 'quiescence' THEN 'quiet deadline' ELSE i.event END AS event, count(*) AS results,
       percentile_cont(ARRAY[0.5,0.95,0.99]) WITHIN GROUP
           (ORDER BY extract(epoch FROM i.completed_at - i.changed_at)) AS seconds_p50_p95_p99
FROM state.session_inputs i JOIN state.session_work w ON w.id = i.work_id
WHERE i.completed_at >= :'lo' AND i.completed_at < :'hi'
  AND i.result NOT IN ('superseded', 'policy_skip', 'no_turn')
GROUP BY 1, 2 ORDER BY 1, 2;

-- The oldest input each actor could take now, and what holds the others back, by the rules of the
-- claims. It describes this moment, also when hi lies in the past. An actor that is switched off has
-- only rows under off, and corrections held by a used-up allowance are under refused, daily_allowance.
SELECT actor, standing, held_by, count(*) AS inputs,
       now() - min(ready_since) AS oldest_ready, now() - min(changed_at) AS oldest_change
FROM state.session_work_standing
GROUP BY 1, 2, 3 ORDER BY 1, 2, 3;

-- Calls and known cost per useful result: an input that stored something. A Claude call has no price.
SELECT actor, completed, useful, calls, refused_calls, calls_without_price,
       round(cost_usd::numeric, 4) AS known_usd,
       round(cost_per_useful_usd::numeric, 6) AS known_usd_per_useful,
       round(calls::numeric / nullif(useful, 0), 2) AS calls_per_useful
FROM state.actor_progress(:'lo', :'hi')
ORDER BY 1;

-- Questions asked again although they had an answer: identical requests for one revision of an input,
-- beyond one for a decision and beyond three for the others, because a vote asks three times. Inputs
-- that failed ask again on purpose and are left out. The calibration line of the turn guard used to
-- carry the time of the attempt, so it is taken out before the comparison. Answers are kept for an
-- input that had to wait (refusals > 0), so there must be no row with had_to_wait = t, except for an
-- attempt that a restart cut off after an earlier wait: compare with the starts in state.boots. The
-- other rows are attempts that a restart cut off.
\if :keeps_answers
SELECT x.actor, x.had_to_wait, coalesce(sum(x.again), 0) AS asked_again, count(DISTINCT x.input_id) AS inputs
FROM (
    SELECT coalesce(a.actor, a.role) AS actor, i.refusals > 0 AS had_to_wait, c.input_id,
           count(*) - CASE a.role WHEN 'decision' THEN 1 ELSE 3 END AS again
    FROM state.session_calls c
    JOIN state.session_inputs i ON i.id = c.input_id
    JOIN llm.call_admissions a ON a.id = c.admission_id
    JOIN llm.calls l ON l.id = a.call_id
    WHERE a.created_at >= :'lo' AND a.created_at < :'hi' AND a.outcome = 'ok'
      AND l.request_body IS NOT NULL AND i.failures = 0
    GROUP BY 1, 2, 3, a.role, c.generation, l.model,
             md5(regexp_replace(l.request_body::text, 'as_of=[0-9T:Z-]+', '', 'g'))
) x WHERE x.again > 0 GROUP BY ROLLUP (x.had_to_wait, x.actor) ORDER BY 2 NULLS LAST, 1 NULLS LAST;
\else
\echo 'had_to_wait: unavailable before migration 20261231210600, so every input that never failed is in one figure'
SELECT x.actor, coalesce(sum(x.again), 0) AS asked_again, count(DISTINCT x.input_id) AS inputs
FROM (
    SELECT coalesce(a.actor, a.role) AS actor, c.input_id,
           count(*) - CASE a.role WHEN 'decision' THEN 1 ELSE 3 END AS again
    FROM state.session_calls c
    JOIN state.session_inputs i ON i.id = c.input_id
    JOIN llm.call_admissions a ON a.id = c.admission_id
    JOIN llm.calls l ON l.id = a.call_id
    WHERE a.created_at >= :'lo' AND a.created_at < :'hi' AND a.outcome = 'ok'
      AND l.request_body IS NOT NULL AND i.failures = 0
    GROUP BY 1, 2, a.role, c.generation, l.model,
             md5(regexp_replace(l.request_body::text, 'as_of=[0-9T:Z-]+', '', 'g'))
) x WHERE x.again > 0 GROUP BY ROLLUP (x.actor) ORDER BY 1 NULLS LAST;
\endif

-- Attempts of the lesson proposer in each hour. Builds before #807 recorded two runs for one attempt
-- under lesson_proposer; later ones record one under session_job:lesson_proposer, and under the old
-- name only their few periodic passes.
SELECT hour, sum(CASE worker WHEN 'lesson_proposer' THEN runs / 2 ELSE runs END) AS attempts
FROM state.worker_hours
WHERE worker IN ('lesson_proposer', 'session_job:lesson_proposer')
  AND hour >= date_trunc('hour', :'lo'::timestamptz) AND hour < :'hi'
GROUP BY 1 ORDER BY 1;

-- The periods in which the allowance of the lesson proposer was used up, cut to clock hours, with the
-- attempts made in them. Each must be under 150, and started_a_call must be 0.
\if :keeps_answers
WITH periods AS (
    SELECT h.hour, greatest(c.claimed_at, h.hour, :'lo') AS lo,
           least(c.until_at, h.hour + interval '1 hour', :'hi') AS hi
    FROM generate_series(date_trunc('hour', :'lo'::timestamptz), :'hi'::timestamptz, interval '1 hour') h(hour)
    JOIN state.allowance_claims c ON c.resource = 'allowance/lesson_proposer' AND c.outcome = 'used_up'
     AND c.until_at > greatest(h.hour, :'lo') AND c.claimed_at < least(h.hour + interval '1 hour', :'hi')
), tried AS (
    SELECT p.hour, p.lo, p.hi, count(c.id) AS attempts,
           count(*) FILTER (WHERE c.outcome = 'used_up') AS checks,
           count(*) FILTER (WHERE c.outcome = 'evidence_only') AS evidence_only,
           count(*) FILTER (WHERE c.outcome = 'started') AS started_a_call
    FROM periods p
    LEFT JOIN state.allowance_claims c ON c.resource = 'allowance/lesson_proposer'
     AND c.claimed_at >= p.lo AND c.claimed_at < p.hi
    GROUP BY 1, 2, 3
)
SELECT hour, round(sum(extract(epoch FROM hi - lo)) / 60, 1) AS minutes_used_up, sum(attempts) AS attempts,
       sum(checks) AS checks, sum(evidence_only) AS evidence_only, sum(started_a_call) AS started_a_call
FROM tried GROUP BY 1 ORDER BY 1;
\else
\echo 'hours with a used-up allowance: unavailable before migration 20261231210600'
\endif

-- Steering steps whose request has no operator turn, by the time from the completion of the request to
-- the end of the step, or to hi while it is open. A step counts when the part of that time beyond six
-- minutes lies in the window, whatever its result.
WITH waits AS (
    SELECT i.result, r.completed_at + interval '6 minutes' AS late_from,
           i.completed_at IS NULL OR i.completed_at >= :'hi' AS open,
           least(coalesce(i.completed_at, :'hi'), :'hi') AS until_at, r.completed_at AS asked_at
    FROM state.session_inputs i
    JOIN state.session_work w ON w.id = i.work_id AND w.actor_kind = 'fleet_steerer'
    JOIN requests.requests r ON r.id = i.request_id
    WHERE i.turn_id IS NULL AND i.event <> 'quiescence' AND r.operator_turn_id IS NULL
)
SELECT count(*) AS beyond_six_minutes,
       count(*) FILTER (WHERE late_from < :'lo') AS late_at_the_start,
       count(*) FILTER (WHERE NOT open) AS ended, count(*) FILTER (WHERE open) AS still_open,
       count(*) FILTER (WHERE open AND result = 'awaiting_turn') AS open_and_tried,
       max(until_at - asked_at) AS longest
FROM waits WHERE until_at > late_from AND until_at > :'lo' AND late_from < :'hi';

\if :keeps_answers
SELECT regexp_replace(i.refused_by, '^session/[0-9]+', 'session') AS last_refused_by, w.actor_kind AS actor,
       count(*) AS inputs, sum(i.refusals) AS waits
FROM state.session_inputs i JOIN state.session_work w ON w.id = i.work_id
WHERE i.refusals > 0 AND coalesce(i.completed_at, 'infinity') >= :'lo' AND i.changed_at < :'hi'
GROUP BY 1, 2 ORDER BY 4 DESC, 1, 2;

SELECT count(*) AS ended_without_a_turn, count(DISTINCT w.session_id) AS sessions
FROM state.session_inputs i JOIN state.session_work w ON w.id = i.work_id
WHERE i.result = 'no_turn' AND i.completed_at >= :'lo' AND i.completed_at < :'hi';
\else
\echo 'waits by the limit that refused, and steps ended as no_turn: unavailable before migration 20261231210600'
\endif

-- The verifier (mike#779), from :since to :hi. A check is one judged request. It is a repeat when the
-- session had a check before it, up to 14 days back. Several calls for one request are its portions.
WITH calls AS (
    SELECT r.id, r.session_id, r.request_id, r.created_at, r.latency_ms, r.cost_usd,
           (r.usage->>'input_tokens')::bigint AS tokens,
           (SELECT count(*) FROM jsonb_object_keys(r.state->'criteria')) AS criteria,
           min(r.request_id) OVER (PARTITION BY r.session_id) AS first_request
      FROM decisions.records r
     WHERE r.point = 'steerer_checklist' AND r.mode = 'on' AND r.outcome = 'ok'
       AND r.created_at >= :'since'::timestamptz - interval '14 days' AND r.created_at < :'hi'
)
SELECT CASE WHEN request_id > first_request THEN 'repeat' ELSE 'first' END AS verifier_check,
       count(DISTINCT (session_id, request_id)) AS checks, count(*) AS calls,
       round(avg(criteria), 1) AS criteria_per_call, round(avg(tokens)) AS input_tokens,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY latency_ms) AS p95_ms, sum(cost_usd) AS cost_usd
  FROM calls WHERE created_at >= :'since' GROUP BY 1 ORDER BY 1;

-- A goal is settled when its last answer in the session was done at 0.8 or more. Rules and criteria for
-- every turn never settle. Asking a settled goal again needs a recorded reason.
WITH asked AS (
    SELECT r.id, r.session_id, r.created_at, c.value->>'text' AS text,
           c.value #>> '{so_far,opened_again}' AS opened_again,
           r.answers->c.key->>'choice' AS choice,
           (r.answers->c.key->'probabilities'->>(r.answers->c.key->>'choice'))::float8 AS probability
      FROM decisions.records r CROSS JOIN LATERAL jsonb_each(r.state->'criteria') c
     WHERE r.point = 'steerer_checklist' AND r.mode = 'on' AND r.outcome = 'ok'
       AND r.created_at >= :'since'::timestamptz - interval '14 days' AND r.created_at < :'hi'
       AND jsonb_typeof(c.value) = 'object'
), before AS (
    SELECT *, lag(choice) OVER w AS last_choice, lag(probability) OVER w AS last_probability
      FROM asked WINDOW w AS (PARTITION BY session_id, text ORDER BY id)
), judged AS (
    SELECT *, last_choice = 'done' AND last_probability >= 0.8
              AND text !~* '^\s*(no|nothing|never|do not|don''t|don’t|without|every|each|always)\s' AS settled
      FROM before WHERE created_at >= :'since'
)
SELECT count(*) AS criteria_asked, count(*) FILTER (WHERE settled) AS settled_asked_again,
       count(*) FILTER (WHERE settled AND opened_again IS NULL) AS without_a_recorded_reason,
       count(*) FILTER (WHERE settled AND choice = 'missing') AS settled_then_missing
  FROM judged;

-- Verdicts written by a model. Tokens not read from cache is what a continued conversation should lower.
WITH written AS (
    SELECT c.*, min(c.operator_turn_id) OVER (PARTITION BY c.session_id) AS first_turn
      FROM llm.calls c JOIN steering.steerers s ON s.id = c.steerer_id AND s.kind = 'verifier'
     WHERE c.role = 'steerer' AND c.outcome = 'ok' AND c.session_id IS NOT NULL
       AND c.created_at >= :'since'::timestamptz - interval '14 days' AND c.created_at < :'hi'
)
SELECT CASE WHEN operator_turn_id > first_turn THEN 'repeat' ELSE 'first' END AS written_verdict,
       count(DISTINCT operator_turn_id) AS turns, count(*) AS calls,
       round(avg(prompt_tokens)) AS input_tokens, round(avg(cached_tokens)) AS cached,
       round(avg(prompt_tokens - coalesce(cached_tokens, 0))) AS not_from_cache,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY latency_ms) AS p95_ms, sum(cost_usd) AS cost_usd
  FROM written WHERE created_at >= :'since' GROUP BY 1 ORDER BY 1;

\if :keeps_assessments
SELECT count(*) AS versions_saved, count(DISTINCT work_id) AS threads,
       count(*) FILTER (WHERE input_done) AS final_versions,
       count(*) FILTER (WHERE input_done AND version > 1) AS continued_an_assessment,
       count(*) FILTER (WHERE NOT input_done) AS earlier_portions,
       max(cardinality(read_calls)) AS most_calls_read, max(octet_length(body::text)) AS largest_bytes
  FROM state.actor_checkpoints WHERE created_at >= :'since' AND created_at < :'hi';

SELECT coalesce(body #>> '{written,started}', body->>'written') AS conversation, count(*) AS verdicts
  FROM state.actor_checkpoints
 WHERE created_at >= :'since' AND created_at < :'hi' AND body ? 'written'
 GROUP BY 1 ORDER BY 2 DESC;

-- Calls of attempts whose claim was lost, apart from the attempt that gave the accepted result.
SELECT CASE WHEN c.fence = i.fence THEN 'accepted' ELSE 'not accepted' END AS attempt,
       count(*) AS calls, count(DISTINCT c.input_id) AS inputs
  FROM state.session_calls c
  JOIN state.session_inputs i ON i.id = c.input_id AND i.completed_at IS NOT NULL
  JOIN state.session_work w ON w.id = i.work_id AND w.actor_kind = 'fleet_steerer'
 WHERE i.completed_at >= :'since' AND i.completed_at < :'hi' GROUP BY 1 ORDER BY 1;
\else
\echo 'assessments saved, conversations and lost attempts: not available before migration 20261231210800'
\endif

SELECT actor_kind, status, retry_reason, count(*) AS subjects_and_instances,
       min(due_at) AS earliest_scheduled, max(last_completed_at) AS latest_completion
FROM state.session_work WHERE status <> 'waiting'
GROUP BY 1, 2, 3 ORDER BY 1, 2, 3;

-- Minutes from the last closed turn to the refresh, over sessions whose last refresh is in the window
-- and has nothing newer pending. Each session counts once, with its last refresh only.
SELECT count(*) AS refreshed_sessions,
       percentile_cont(ARRAY[0.5,0.95,0.99]) WITHIN GROUP
           (ORDER BY extract(epoch FROM last_completed_at - input_closed_at) / 60) AS minutes_p50_p95_p99
FROM state.session_work
WHERE actor_kind = 'roster_side_call' AND last_result = 'roster_updated'
  AND pending_generation = processed_generation
  AND last_completed_at >= :'lo' AND last_completed_at < :'hi';

-- Every change of a work row to failed, reopened rows included. shared_refusals is expected to be 0.
SELECT w.actor_kind, count(*) AS changes_to_failed, count(DISTINCT f.work_id) AS rows_failed,
       count(*) FILTER (WHERE f.retry_reason LIKE 'shared\_refusal:%') AS shared_refusals,
       count(*) FILTER (WHERE w.status <> 'failed') AS reopened_since
FROM state.session_work_failures f JOIN state.session_work w ON w.id = f.work_id
WHERE f.failed_at >= :'lo' AND f.failed_at < :'hi'
GROUP BY ROLLUP (w.actor_kind) ORDER BY 1 NULLS LAST;

SELECT w.actor_kind, left(f.retry_reason, 80) AS reason, count(*) AS changes_to_failed
FROM state.session_work_failures f JOIN state.session_work w ON w.id = f.work_id
WHERE f.failed_at >= :'lo' AND f.failed_at < :'hi'
GROUP BY 1, 2 ORDER BY 3 DESC, 1, 2;

-- Sessions given up after the six-hour lookback without a refresh for their last closed turn.
SELECT count(*) AS retired_after_six_hours,
       count(*) FILTER (WHERE last_completed_at IS NULL) AS never_refreshed
FROM state.session_work
WHERE actor_kind = 'roster_side_call' AND last_result = 'no_longer_due'
  AND updated_at >= :'lo' AND updated_at < :'hi'
  AND updated_at >= input_closed_at + interval '6 hours';

-- Fallback calls share one hourly allowance: 60 for the roster, 12 of the same count for Claude.
SELECT date_trunc('hour', created_at) AS hour, count(*) AS fallback_calls,
       count(*) FILTER (WHERE provider = 'claude') AS claude_calls
FROM llm.call_admissions
WHERE side_call_fallback AND created_at >= :'lo' AND created_at < :'hi'
GROUP BY 1 ORDER BY 1;

-- A roster memo shows the name included in a briefing, not a client acknowledgement.
SELECT m.value->>'awaiting_client' AS awaiting_client,
       count(DISTINCT m.session_uuid) AS briefing_sessions,
       count(DISTINCT s.id) AS refreshed_peers, count(*) AS matching_names
FROM state.session_memos m
CROSS JOIN LATERAL jsonb_array_elements(m.value #> '{roster,peers}') peer
JOIN sessions.sessions s ON s.session_uuid::text = peer->>0
JOIN state.session_work w ON w.session_id = s.id AND w.actor_kind = 'roster_side_call'
JOIN sessions.session_goals g ON g.session_id = s.id
WHERE m.kind = 'roster_delivered' AND m.updated_at > w.last_completed_at
  AND w.last_result = 'roster_updated' AND g.display_name = peer->>1
  AND w.last_completed_at >= :'lo' AND w.last_completed_at < :'hi'
GROUP BY 1;

SELECT w.purpose, l.gone_at IS NOT NULL AS gone, count(*) AS jobs,
       count(w.last_error) AS errors,
       count(*) FILTER (WHERE w.reason = 'checkout_absent') AS waiting_for_checkout,
       count(*) FILTER (WHERE w.pending > w.processed) AS outstanding
FROM state.knowledge_work w JOIN projects.locations l USING (location_uuid)
WHERE NOT w.retired GROUP BY 1, 2 ORDER BY 1, 2;

SELECT role, status, lease_fresh, last_skip FROM state.worker_roles
WHERE role = 'supply_verdict' OR (status = 'running' AND NOT lease_fresh);
ROLLBACK;
