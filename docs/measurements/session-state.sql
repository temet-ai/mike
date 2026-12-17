\set ON_ERROR_STOP on
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '5s';
SET LOCAL lock_timeout = '2s';
SET LOCAL TIME ZONE 'UTC';
SELECT now() - interval '24 hours' AS lo, now() AS hi \gset
SELECT :'lo'::timestamptz AS window_start, :'hi'::timestamptz AS window_end, current_user;
SELECT left(build_sha, 9) AS build, count(DISTINCT machine_uuid) AS fresh_machines
FROM state.boots
WHERE stopped_at IS NULL AND heartbeat_at >= now() - interval '180 seconds'
GROUP BY 1;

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

-- A successful retry may cross fences without committing a second effect.
WITH matches AS (
    SELECT a.actor, c.input_id, c.generation, l.model, md5(l.request_body::text),
           count(*) AS calls, count(DISTINCT c.fence) AS fences
    FROM state.session_calls c
    JOIN llm.call_admissions a ON a.id = c.admission_id
    JOIN llm.calls l ON l.id = a.call_id
    WHERE a.created_at >= :'lo' AND a.created_at < :'hi'
      AND a.outcome = 'ok' AND l.request_body IS NOT NULL
    GROUP BY 1, 2, 3, 4, 5
)
SELECT actor, sum(calls) AS successful_with_body, sum(calls - 1) AS extra_identical,
       count(*) FILTER (WHERE fences > 1) AS repeated_across_fences
FROM matches GROUP BY 1 ORDER BY 1;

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
