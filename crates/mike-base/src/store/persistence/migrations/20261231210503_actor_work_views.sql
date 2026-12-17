-- Where the work of each actor stands, what each actor did in a period, and which of it needs
-- attention. /api/mike/state, /api/state/measures, the Settings row and the Wright check
-- scoped_work_stuck all read state.actor_work.
SET LOCAL lock_timeout = '2s';

-- One row for each open session_work subject, judged by the input its claim would look at first.
-- It repeats the rules of claim_input.sql and roster_claim.sql, which keep their own copies because
-- every step runs them; the tests ready_is_what_the_claim_takes compare the two. A producer that
-- adds a rule to its claim adds it here too.
--   running, failed: the row says so.
--   left_out: a session the claim never takes. off: switched off, or its only machine is down.
--   scheduled: due later on purpose. waiting: held by an earlier step, or asked again later.
--   refused: a limit, a pause, or no machine that can serve it. ready: the claim takes it now.
-- Two claims take parameters. The session judge's allowance is read for the model and rubric of the
-- newest attempt, and the roster's window is the WINDOW of mike-launch's roster_worker.
-- A machine speaks through the record its loop wrote in this boot. One without a record can take the
-- work, so a loop that never started is noticed. A build that does not know the loop says nothing.
CREATE VIEW state.session_work_standing AS
WITH actors (actor, worker) AS (
    VALUES ('turn_judge', 'session_job:turn_judge'),
           ('session_judge', 'session_job:session_judge'),
           ('steering_intake', 'session_job:steering_intake'),
           ('fleet_steerer', 'session_job:fleet_steerer'),
           ('turn_guard_label', 'session_job:turn_guard_label'),
           ('reply_label', 'session_job:reply_label'),
           ('lesson_proposer', 'session_job:lesson_proposer'),
           ('steering_delivery', 'session_job:steering_delivery'),
           ('judge_effect', 'session_job:judge_effect'),
           ('roster_side_call', 'side_call_roster')
),
loops AS MATERIALIZED (
    SELECT a.actor, m.machine_uuid, m.up, m.started_at,
           CASE WHEN NOT coalesce(b.expected_workers @> ARRAY[a.worker], true) THEN 'other_build'
                WHEN w.last_outcome = 'declined' THEN 'cannot_serve'
                WHEN w.last_skip IN ('toggle_off', 'disabled_setting') THEN 'off'
                WHEN w.last_skip IN ('cannot_serve', 'machine_fenced', 'newer_build',
                                     'state_unavailable') THEN 'cannot_serve'
                WHEN w.last_skip IN ('call_limit_reached', 'usage_limited') THEN 'call_limit'
                ELSE 'able' END AS says
      FROM state.machine_now m
      JOIN state.boots b ON b.id = m.boot_id
     CROSS JOIN actors a
      LEFT JOIN state.workers w
             ON w.machine_uuid = m.machine_uuid AND w.boot_id = m.boot_id AND w.worker = a.worker
),
fleet AS MATERIALIZED (
    SELECT actor,
           bool_and(says = 'off') AS all_off,
           bool_or(says = 'able') AS any_able,
           bool_or(says = 'call_limit') AS any_limited,
           min(started_at) FILTER (WHERE says = 'able') AS able_since
      FROM loops
     WHERE up AND says <> 'other_build'
     GROUP BY actor
),
judge AS MATERIALIZED (
    SELECT a.judge_model, a.rubric_version,
           coalesce((SELECT (c.value #>> '{}')::bigint FROM config.settings c
                      WHERE c.key = 'session_judge.max_attempts_per_day'), 3) AS daily_limit
      FROM session_judges.attempts a
     WHERE a.judge_model NOT LIKE 'shadow:%'
     ORDER BY a.last_attempt_at DESC
     LIMIT 1
),
inputs AS (
    SELECT w.id AS work_id, w.session_id, w.actor_kind AS actor, w.actor_instance,
           i.id AS input_id, GREATEST(i.failures, w.attempts) AS attempts, w.updated_at,
           GREATEST(i.changed_at, CASE WHEN settle.held AND l.last_active_at < now() - interval '20 hours'
                                       THEN l.last_active_at + interval '20 hours' END) AS changed_at,
           GREATEST(i.due_at, w.due_at, t.judge_next_attempt_at, earlier.done_at,
                    pause.until_at, tries.free_at,
                    CASE WHEN settle.held AND l.lifecycle <> 'ended'
                         THEN l.last_active_at + interval '20 hours' END) AS due_at,
           s.machine_uuid AS host,
           CASE
               WHEN w.status = 'failed' THEN 'failed/' || w.retry_reason
               WHEN w.status = 'running' AND w.claim_expires_at > now() THEN 'running/'
               WHEN w.status = 'running' THEN 'waiting/claim_expired'
               WHEN w.actor_kind = 'steering_delivery' AND s.machine_uuid IS NULL
                   THEN 'left_out/no_machine'
               WHEN w.actor_kind IN ('turn_judge', 'session_judge')
                    AND coalesce(s.kind, 'unknown') NOT IN ('interactive', 'stage', 'unknown')
                   THEN 'left_out/session_kind'
               WHEN w.actor_kind IN ('turn_judge', 'session_judge')
                    AND NOT coalesce(l.last_active_at > now() - interval '24 hours', false)
                   THEN 'left_out/session_quiet'
               WHEN i.due_at > now() AND i.result IN ('settling', 'awaiting_delivery',
                    'uncertain_delivery', 'delivery_recheck') THEN 'scheduled/' || i.result
               WHEN i.due_at > now() AND i.result = 'toggle_off' THEN 'off/switched_off'
               WHEN i.due_at > now() AND i.result IN ('budget', 'admission', 'refused', 'policy',
                    'resource_refused', 'session_cap', 'no_client', 'client', 'bundle',
                    'proposer_unavailable') THEN 'refused/' || i.result
               WHEN i.due_at > now() AND i.result IS NOT NULL THEN 'waiting/' || i.result
               WHEN i.due_at > now() THEN 'scheduled/due_later'
               WHEN w.due_at > now()
                   THEN 'waiting/' || coalesce(nullif(w.retry_reason, ''), 'due_later')
               WHEN pause.until_at > now() THEN 'refused/session_cap'
               WHEN t.judge_next_attempt_at > now() THEN 'waiting/judge_backoff'
               WHEN settle.held AND l.lifecycle <> 'ended'
                    AND l.last_active_at > now() - interval '20 hours' THEN 'scheduled/session_open'
               WHEN earlier.open THEN 'waiting/earlier_step'
               WHEN tries.spent THEN 'refused/daily_allowance'
               WHEN tries.backoff THEN 'waiting/judge_backoff'
           END AS found
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id = w.session_id
      LEFT JOIN sessions.session_lifecycle l ON l.session_id = w.session_id
     CROSS JOIN LATERAL (
           SELECT ii.*
             FROM state.session_inputs ii
            WHERE ii.work_id = w.id AND ii.completed_at IS NULL
            ORDER BY (ii.due_at <= now()
                      OR (w.actor_kind NOT IN ('turn_guard_label', 'reply_label')
                          AND (w.actor_kind <> 'steering_delivery'
                               OR coalesce(ii.result, '') NOT IN
                                  ('awaiting_delivery', 'uncertain_delivery')))) DESC,
                     ii.evidence_seq, ii.phase, ii.id
            LIMIT 1
           ) i
      LEFT JOIN state.session_resource_pause pause
             ON w.actor_kind NOT IN ('judge_effect', 'steering_delivery')
            AND pause.resource = 'session/' || w.session_id
      LEFT JOIN memory.operator_turns t ON w.actor_kind = 'turn_judge' AND t.id = i.turn_id
      LEFT JOIN LATERAL (
           SELECT true AS held
             FROM memory.turn_facts f
            WHERE w.actor_kind = 'turn_judge' AND i.event = 'facts'
              AND f.operator_turn_id = i.turn_id AND f.next_state = 'none_session_settled'
            LIMIT 1
           ) settle ON true
      LEFT JOIN LATERAL (
           SELECT bool_or(e.completed_at IS NULL) AS open, max(e.completed_at) AS done_at
             FROM state.session_inputs e
            WHERE w.actor_kind = 'fleet_steerer'
              AND e.request_id = i.request_id AND e.event = i.event
              AND (e.precedence, e.id) < (i.precedence, i.id)
           ) earlier ON true
      LEFT JOIN LATERAL (
           SELECT held.allowed_at >= now() AS spent, held.retry_at >= now() AS backoff,
                  GREATEST(held.allowed_at, held.retry_at) AS free_at
             FROM (SELECT CASE WHEN a.window_attempts >= j.daily_limit
                               THEN a.window_started_at + interval '24 hours' END AS allowed_at,
                          CASE WHEN a.consecutive_failures > 0
                               THEN a.last_attempt_at
                                    + least(interval '5 minutes'
                                            * power(2, least(a.consecutive_failures, 10) - 1),
                                            interval '24 hours') END AS retry_at
                     FROM judge j
                     JOIN session_judges.attempts a
                       ON a.judge_model = j.judge_model AND a.rubric_version = j.rubric_version
                    WHERE w.actor_kind = 'session_judge' AND a.session_id = w.session_id) held
           ) tries ON true
     WHERE w.status <> 'waiting' AND w.actor_kind <> 'roster_side_call'
),
roster AS (
    SELECT w.id AS work_id, w.session_id, w.actor_kind AS actor, w.actor_instance,
           NULL::bigint AS input_id, w.attempts, w.updated_at, w.input_changed_at AS changed_at,
           GREATEST(w.due_at, w.input_closed_at + interval '2 minutes',
                    g.updated_at + interval '15 minutes') AS due_at,
           s.machine_uuid AS host,
           CASE
               WHEN w.status = 'failed' THEN 'failed/' || w.retry_reason
               WHEN w.status = 'running' AND w.claim_expires_at > now() THEN 'running/'
               WHEN w.status = 'running' THEN 'waiting/claim_expired'
               WHEN w.actor_instance <> 'default' OR w.purpose <> 'identity'
                    OR w.pending_generation <= w.processed_generation THEN 'left_out/no_input'
               WHEN w.attempts >= 8 THEN 'left_out/attempts_used'
               WHEN w.input_closed_at <= now() - interval '6 hours' THEN 'left_out/turn_too_old'
               WHEN coalesce(s.kind, 'unknown') NOT IN
                    ('interactive', 'stage', 'unknown', 'fleet_seat', 'template', 'codex')
                   THEN 'left_out/session_kind'
               WHEN l.lifecycle = 'ended' THEN 'left_out/session_ended'
               WHEN NOT coalesce(l.last_active_at > now() - interval '1 day', false)
                   THEN 'left_out/session_quiet'
               WHEN g.set_by IS DISTINCT FROM 'side-call' AND g.updated_at >= w.input_changed_at
                   THEN 'left_out/set_by_hand'
               WHEN w.due_at > now() AND starts_with(w.retry_reason, 'shared_refusal: ') THEN 'refused/call_limit'
               WHEN w.due_at > now() AND starts_with(w.retry_reason, 'session_refusal: ') THEN 'refused/session_cap'
               WHEN w.due_at > now() AND w.retry_reason <> '' THEN 'waiting/retry'
               WHEN w.due_at > now() THEN 'scheduled/due_later'
               WHEN w.input_closed_at >= now() - interval '2 minutes' THEN 'scheduled/settling'
               WHEN g.updated_at >= now() - interval '15 minutes' THEN 'scheduled/refreshed_lately'
               WHEN usage.calls >= cap.calls THEN 'refused/session_cap'
           END AS found
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id = w.session_id
      LEFT JOIN sessions.session_lifecycle l ON l.session_id = w.session_id
      LEFT JOIN sessions.session_goals g ON g.session_id = w.session_id
     CROSS JOIN LATERAL (
           SELECT count(*) AS calls
             FROM llm.call_attempts c
            WHERE c.session_id = w.session_id AND c.created_at > now() - interval '24 hours'
              AND (c.actor IS NULL
                   OR c.actor NOT IN ('rejudge', 'eval', 'supply_verdict_history'))
           ) usage
     CROSS JOIN (
           SELECT coalesce((SELECT (c.value #>> '{}')::bigint FROM config.settings c
                             WHERE c.key = 'session_actors.daily_call_cap'), 500) AS calls
           ) cap
     WHERE w.status <> 'waiting' AND w.actor_kind = 'roster_side_call'
),
hosted AS (
    SELECT o.*,
           CASE WHEN o.actor = 'steering_delivery' THEN h.started_at ELSE f.able_since END AS able_since,
           CASE
               WHEN o.found LIKE 'failed/%' OR o.found LIKE 'running/%'
                    OR o.found LIKE 'left_out/%' THEN NULL
               WHEN o.actor = 'steering_delivery' AND NOT coalesce(h.up, false) THEN 'off/host_down'
               WHEN o.actor = 'steering_delivery' AND h.says = 'off' THEN 'off/switched_off'
               WHEN o.actor <> 'steering_delivery' AND f.all_off THEN 'off/switched_off'
           END AS stopped,
           CASE
               WHEN o.actor = 'steering_delivery' AND h.says NOT IN ('able', 'other_build') THEN 'refused/' || h.says
               WHEN o.actor <> 'steering_delivery' AND NOT f.any_able
                   THEN CASE WHEN f.any_limited THEN 'refused/call_limit'
                             ELSE 'refused/cannot_serve' END
           END AS unserved
      FROM (SELECT * FROM inputs UNION ALL SELECT * FROM roster) o
      LEFT JOIN fleet f ON f.actor = o.actor
      LEFT JOIN loops h ON o.actor = 'steering_delivery' AND h.actor = o.actor
                       AND h.machine_uuid = o.host
),
decided AS (
    SELECT h.*, coalesce(h.stopped, h.found, h.unserved, 'ready/') AS said FROM hosted h
)
SELECT work_id, session_id, actor, actor_instance, input_id,
       split_part(said, '/', 1) AS standing,
       nullif(substr(said, strpos(said, '/') + 1), '') AS held_by,
       CASE WHEN said = 'ready/' THEN GREATEST(due_at, able_since) END AS ready_since,
       changed_at,
       attempts,
       updated_at
  FROM decided;

COMMENT ON VIEW state.session_work_standing IS
    'mike#782: where each open piece of work per session stands, as its claim would see it.';

-- What each actor did in the period [p_from, p_to).
--   completed, useful: inputs finished, and those that stored a result. For the roster they are the
--     sessions whose last refresh is in the period. For supply_verdict they are verdicts stored.
--   p50, p95, p99: seconds from the change to the result, without superseded and skipped inputs.
--   calls, refused_calls: model calls made, also those without a receipt, and calls a limit refused. A call made for a piece of
--     session work counts under the actor of that work, and detail names the points it asked at.
--   repeated_calls: successful calls that asked again what was answered in the period. In
--     decisions.records that is each call after the first for one point, session, judged item,
--     question set, state and questions. For other calls it is each after the third for one actor,
--     session, model and request, because a vote asks three times on purpose. Only bodies of one
--     stored size are read and compared, since reading every body of a week takes over 10 seconds.
--   A column is null where the actor has nothing that could be counted.
-- The planner expects one decision record for a period and then joins it to every call of the period
-- in turn, which takes 3 seconds for a day. Without nested loops a day takes 0.2 seconds.
CREATE FUNCTION state.actor_progress(p_from timestamptz, p_to timestamptz)
RETURNS TABLE (
    actor text, completed bigint, useful bigint, last_useful_at timestamptz,
    p50_secs float8, p95_secs float8, p99_secs float8,
    calls bigint, refused_calls bigint, repeated_calls bigint,
    cost_usd float8, calls_without_price bigint, cost_per_useful_usd float8, detail jsonb
)
LANGUAGE sql STABLE
SET enable_nestloop = off AS $$
WITH made AS MATERIALIZED (
    SELECT c.id, c.generation_id, c.session_id, c.model, c.role, c.outcome, c.cost_usd,
           c.created_at, c.request_body,
           coalesce(w.actor_kind, c.actor,
                    CASE c.role WHEN 'judge_worker' THEN 'turn_judge' ELSE c.role END) AS actor,
           coalesce(c.actor, c.role) AS point,
           c.outcome LIKE 'refused%' AS refused
      FROM llm.calls c
      LEFT JOIN llm.call_admissions a ON a.call_id = c.id
      LEFT JOIN state.session_calls sc ON sc.admission_id = a.id
      LEFT JOIN state.session_inputs i ON i.id = sc.input_id
      LEFT JOIN state.session_work w ON w.id = i.work_id
     WHERE c.created_at >= p_from AND c.created_at < p_to
    UNION ALL
    SELECT a.id, NULL, a.session_id, NULL, a.role, a.outcome, NULL, a.created_at, NULL,
           coalesce(w.actor_kind, a.actor,
                    CASE a.role WHEN 'judge_worker' THEN 'turn_judge' ELSE a.role END),
           coalesce(a.actor, a.role), false
      FROM llm.call_admissions a
      LEFT JOIN state.session_calls sc ON sc.admission_id = a.id
      LEFT JOIN state.session_inputs i ON i.id = sc.input_id
      LEFT JOIN state.session_work w ON w.id = i.work_id
     WHERE a.call_id IS NULL AND a.created_at >= p_from AND a.created_at < p_to
),
decided AS MATERIALIZED (
    SELECT coalesce(m.actor, r.point) AS actor, r.id, r.created_at, r.point, r.session_id,
           coalesce(r.composed #>> '{verdict,item_id}', r.composed ->> 'item_id') AS item,
           r.question_set_hash, r.state, r.questions,
           pg_column_size(r.state) AS state_size, pg_column_size(r.questions) AS questions_size
      FROM decisions.records r
      LEFT JOIN made m ON m.generation_id = r.generation_id AND m.role = 'decision'
     WHERE r.created_at >= p_from AND r.created_at < p_to AND r.outcome = 'ok'
),
decided_again AS (
    SELECT actor,
           row_number() OVER (PARTITION BY actor, point, session_id, item, question_set_hash,
                                           jsonb_hash_extended(state, 0),
                                           jsonb_hash_extended(questions, 0)
                              ORDER BY created_at, id) AS nth
      FROM (SELECT d.*, count(*) OVER (PARTITION BY d.actor, d.point, d.session_id, d.item,
                                                    d.question_set_hash, d.state_size,
                                                    d.questions_size) AS alike
              FROM decided d) sized
     WHERE alike > 1
),
asked_again AS (
    SELECT actor,
           row_number() OVER (PARTITION BY actor, session_id, model,
                                           jsonb_hash_extended(request_body, 0)
                              ORDER BY created_at, id) AS nth
      FROM (SELECT m.*, count(*) OVER (PARTITION BY m.actor, m.session_id, m.model,
                                                    pg_column_size(m.request_body)) AS alike
              FROM made m
             WHERE m.role <> 'decision' AND m.outcome = 'ok' AND m.request_body IS NOT NULL) sized
     WHERE alike > 3
),
repeats AS (
    SELECT actor, count(*) AS calls
      FROM (SELECT actor FROM decided_again WHERE nth > 1
            UNION ALL
            SELECT actor FROM asked_again WHERE nth > 3) again
     GROUP BY actor
),
points AS (
    SELECT actor, jsonb_object_agg(point, calls) FILTER (WHERE calls > 0) AS asked_at,
           sum(calls)::bigint AS calls, sum(refused)::bigint AS refused,
           sum(cost) AS cost, sum(unpriced)::bigint AS unpriced
      FROM (SELECT m.actor, m.point,
                   count(*) FILTER (WHERE NOT m.refused) AS calls,
                   count(*) FILTER (WHERE m.refused) AS refused,
                   sum(m.cost_usd) AS cost,
                   count(*) FILTER (WHERE NOT m.refused AND m.cost_usd IS NULL) AS unpriced
              FROM made m
             GROUP BY m.actor, m.point) each_point
     GROUP BY actor
),
results AS (
    SELECT w.actor_kind AS actor, i.completed_at AS done_at, i.result_id IS NOT NULL AS useful,
           CASE WHEN i.result NOT IN ('superseded', 'policy_skip')
                THEN EXTRACT(EPOCH FROM i.completed_at - i.changed_at)::float8 END AS secs
      FROM state.session_inputs i
      JOIN state.session_work w ON w.id = i.work_id
     WHERE i.completed_at >= p_from AND i.completed_at < p_to
    UNION ALL
    SELECT w.actor_kind, w.last_completed_at, w.last_result = 'roster_updated',
           CASE WHEN w.last_completed_at >= w.input_changed_at
                THEN EXTRACT(EPOCH FROM w.last_completed_at - w.input_changed_at)::float8 END
      FROM state.session_work w
     WHERE w.actor_kind = 'roster_side_call'
       AND w.last_completed_at >= p_from AND w.last_completed_at < p_to
    UNION ALL
    SELECT CASE WHEN h.item IS NULL THEN 'supply_verdict' ELSE 'supply_verdict_history' END,
           v.judged_at, true,
           CASE WHEN h.item IS NULL
                THEN EXTRACT(EPOCH FROM v.judged_at - s.supplied_at)::float8 END
      FROM memory.supplied_item_verdicts v
      JOIN memory.supplied_items s ON s.id = v.supplied_item_id
      LEFT JOIN (SELECT DISTINCT d.item FROM decided d
                  WHERE d.actor = 'supply_verdict_history') h ON h.item = v.supplied_item_id::text
     WHERE v.judged_at >= p_from AND v.judged_at < p_to
),
done AS (
    SELECT r.actor, count(*) AS completed, count(*) FILTER (WHERE r.useful) AS useful,
           max(r.done_at) FILTER (WHERE r.useful) AS last_useful_at,
           percentile_cont(ARRAY[0.5, 0.95, 0.99]) WITHIN GROUP (ORDER BY r.secs) AS secs
      FROM results r
     GROUP BY r.actor
)
SELECT actor, d.completed, d.useful, d.last_useful_at, d.secs[1], d.secs[2], d.secs[3],
       coalesce(p.calls, 0), coalesce(p.refused, 0), coalesce(a.calls, 0),
       p.cost, coalesce(p.unpriced, 0), p.cost / nullif(d.useful, 0),
       jsonb_strip_nulls(jsonb_build_object(
           'points', p.asked_at,
           'latency', CASE actor
               WHEN 'roster_side_call' THEN 'the last refresh of each session'
               WHEN 'supply_verdict' THEN 'from the supply of an item to its verdict' END))
  FROM points p
  FULL JOIN done d USING (actor)
  LEFT JOIN repeats a USING (actor)
$$;

COMMENT ON FUNCTION state.actor_progress(timestamptz, timestamptz) IS
    'mike#782: what each actor finished, how long it took, and what it asked twice, in a period.';

-- One row for each actor that takes work per session, judges supplied items or keeps project
-- knowledge, and for any other actor that repeats its calls. The counts are null for an actor whose
-- work is not queued per piece. An input given up after its eighth failure counts as failed for a
-- day. problems names what needs attention, and its limits are written
-- only here: off, left_out and scheduled work never makes a problem.
CREATE VIEW state.actor_work AS
WITH actors (actor, position) AS (
    VALUES ('turn_judge', 1), ('session_judge', 2), ('judge_effect', 3), ('steering_intake', 4),
           ('fleet_steerer', 5), ('steering_delivery', 6), ('turn_guard_label', 7),
           ('reply_label', 8), ('lesson_proposer', 9), ('roster_side_call', 10),
           ('supply_verdict', 11), ('supply_verdict_history', 12),
           ('knowledge_catalog', 13), ('knowledge_checkout', 14), ('knowledge_collect', 15)
),
pieces AS (
    SELECT actor, standing, ready_since, changed_at, attempts, updated_at
      FROM state.session_work_standing
    UNION ALL
    SELECT w.actor_kind, 'failed', NULL, i.changed_at, i.failures, i.completed_at
      FROM state.session_inputs i
      JOIN state.session_work w ON w.id = i.work_id
     WHERE i.completed_at > now() - interval '24 hours' AND i.failures >= 8
    UNION ALL
    SELECT 'knowledge_' || k.purpose,
           CASE WHEN k.expires_at > now() THEN 'running'
                WHEN NOT coalesce(m.up, false) THEN 'off'
                WHEN k.due_at <= now() THEN 'ready'
                WHEN k.attempts > 0 THEN 'waiting'
                ELSE 'scheduled' END,
           GREATEST(k.due_at, m.started_at), NULL, k.attempts, now()
      FROM state.knowledge_work k
      LEFT JOIN state.machine_now m ON m.machine_uuid = k.machine_uuid
     WHERE NOT k.retired
),
standings AS (
    SELECT actor,
           count(*) FILTER (WHERE standing = 'ready') AS ready,
           count(*) FILTER (WHERE standing = 'running') AS running,
           count(*) FILTER (WHERE standing = 'refused') AS refused,
           count(*) FILTER (WHERE standing = 'waiting') AS waiting,
           count(*) FILTER (WHERE standing = 'scheduled') AS scheduled,
           count(*) FILTER (WHERE standing = 'left_out') AS left_out,
           count(*) FILTER (WHERE standing = 'off') AS off,
           count(*) FILTER (WHERE standing = 'failed') AS failed,
           min(ready_since) FILTER (WHERE standing = 'ready') AS ready_since,
           min(changed_at) FILTER (WHERE standing IN ('refused', 'waiting')) AS held_since,
           max(attempts) FILTER (WHERE standing IN ('ready', 'running', 'refused', 'waiting')
                OR (standing = 'failed' AND updated_at > now() - interval '24 hours')) AS attempts
      FROM pieces
     GROUP BY actor
),
passes AS (
    SELECT DISTINCT ON (w.worker) w.worker AS actor, w.last_useful_at,
           w.last_outcome = 'failed' OR w.last_skip = 'usage_limited'
               OR w.last_result ->> 'reason' IS NOT NULL AS faulty
      FROM state.workers w
      JOIN state.machine_now m ON m.machine_uuid = w.machine_uuid AND m.up
     WHERE w.worker = 'supply_verdict'
     ORDER BY w.worker, w.last_finished_at DESC NULLS LAST
),
day AS (
    SELECT * FROM state.actor_progress(now() - interval '24 hours', now())
),
figures AS (
    SELECT actor, coalesce(a.position, 100) AS position,
           a.actor IS NOT NULL AND actor NOT LIKE 'supply_verdict%' AS queued,
           s.ready, s.running, s.refused, s.waiting, s.scheduled, s.left_out, s.off, s.failed,
           EXTRACT(EPOCH FROM now() - s.ready_since)::float8 AS oldest_ready_secs,
           EXTRACT(EPOCH FROM now() - s.held_since)::float8 AS oldest_held_secs,
           s.attempts, d.completed, d.useful,
           GREATEST(d.last_useful_at, p.last_useful_at) AS last_useful_at,
           d.p50_secs, d.p95_secs, d.p99_secs,
           coalesce(d.calls, 0) AS calls, coalesce(d.refused_calls, 0) AS refused_calls,
           coalesce(d.repeated_calls, 0) AS repeated_calls,
           d.cost_usd, coalesce(d.calls_without_price, 0) AS calls_without_price,
           d.cost_per_useful_usd, d.detail, coalesce(p.faulty, false) AS faulty
      FROM actors a
      FULL JOIN day d USING (actor)
      LEFT JOIN standings s USING (actor)
      LEFT JOIN passes p USING (actor)
),
judged AS (
    SELECT f.*,
           array_remove(ARRAY[
               CASE WHEN f.oldest_ready_secs > 1800 THEN 'ready_not_taken' END,
               CASE WHEN f.oldest_held_secs > 21600 THEN 'held_too_long' END,
               CASE WHEN f.attempts >= 8 THEN 'keeps_failing' END,
               CASE WHEN f.repeated_calls >= 20 AND f.repeated_calls * 10 >= f.calls
                    THEN 'repeats_calls' END,
               CASE WHEN f.faulty
                     AND coalesce(f.last_useful_at < now() - interval '6 hours', true)
                    THEN 'stores_nothing' END
           ], NULL) AS problems
      FROM figures f
)
SELECT actor, position,
       CASE WHEN queued THEN coalesce(ready, 0) END AS ready,
       CASE WHEN queued THEN coalesce(running, 0) END AS running,
       CASE WHEN queued THEN coalesce(refused, 0) END AS refused,
       CASE WHEN queued THEN coalesce(waiting, 0) END AS waiting,
       CASE WHEN queued THEN coalesce(scheduled, 0) END AS scheduled,
       CASE WHEN queued THEN coalesce(left_out, 0) END AS left_out,
       CASE WHEN queued THEN coalesce(off, 0) END AS off,
       CASE WHEN queued THEN coalesce(failed, 0) END AS failed,
       oldest_ready_secs, oldest_held_secs, attempts AS most_attempts,
       completed, useful, last_useful_at, p50_secs, p95_secs, p99_secs,
       calls, refused_calls, repeated_calls, cost_usd, calls_without_price, cost_per_useful_usd,
       detail, problems
  FROM judged
 WHERE position < 100 OR cardinality(problems) > 0;

COMMENT ON VIEW state.actor_work IS
    'mike#782: the standing of each actor''s work now, its last 24 hours, and what needs attention.';
