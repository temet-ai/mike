-- mike#775: an input that has to wait keeps the answers it has, the pause and the input name the
-- limit that refused, and the lesson proposer's daily allowance is taken when a correction is claimed.
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_inputs
    ADD COLUMN answers jsonb,
    ADD COLUMN refused_by text,
    ADD COLUMN refusals integer NOT NULL DEFAULT 0;
COMMENT ON COLUMN state.session_inputs.answers IS
    'Model answers of earlier attempts, by the fingerprint of the request. Cleared when the input fails or ends.';
COMMENT ON COLUMN state.session_inputs.refused_by IS
    'The resource and the limit that made the last refused attempt wait, such as claude: rate_limit.';
COMMENT ON COLUMN state.session_inputs.refusals IS
    'How many attempts had to wait because a resource refused.';

ALTER TABLE state.session_resource_pause ADD COLUMN cause text NOT NULL DEFAULT '';
COMMENT ON COLUMN state.session_resource_pause.cause IS 'The limit that set until_at.';

-- Claims of corrections lock this row, so it is always there.
INSERT INTO state.session_resource_pause (resource, until_at)
VALUES ('allowance/lesson_proposer', now()) ON CONFLICT (resource) DO NOTHING;

-- One row for each claim under a shared allowance, and one each time a claim found it used up.
CREATE TABLE state.allowance_claims (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    resource text NOT NULL,
    input_id bigint NOT NULL REFERENCES state.session_inputs ON DELETE CASCADE,
    claimed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    outcome text NOT NULL CHECK (outcome IN ('started', 'evidence_only', 'used_up')),
    until_at timestamptz,
    CHECK ((outcome = 'used_up') = (until_at IS NOT NULL))
);
CREATE INDEX allowance_claims_input ON state.allowance_claims (input_id);
CREATE INDEX allowance_claims_when ON state.allowance_claims (resource, claimed_at);

-- A correction at or above the confidence limit is put to a model. One below it is only recorded as
-- evidence. The limit is compared as real: 0.7 stored as real is below 0.7 as double precision.
CREATE FUNCTION state.correction_needs_call(verdict bigint, min_confidence real) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM memory.turn_verdicts v
                    WHERE v.id = verdict AND v.confidence >= min_confidence)
$$;

-- As in 20261231210100, with two changes. A correction may finish while an earlier one of its session
-- is open: each is keyed by its own verdict, and evidence that needs no call is taken from behind one
-- that waits for the allowance. The kept answers go when the input ends or fails.
CREATE OR REPLACE FUNCTION state.finish_session_input(
    wid bigint, token bigint, item bigint, revision bigint, outcome text, receipt bigint,
    delay_secs integer, failed boolean
) RETURNS boolean LANGUAGE plpgsql AS $$
DECLARE
    w state.session_work;
    next_due timestamptz;
    accepted boolean;
BEGIN
    SELECT * INTO w FROM state.session_work
    WHERE id=wid AND fence=token AND status='running' AND claim_expires_at>clock_timestamp()
    FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    UPDATE state.session_inputs AS picked
       SET result=outcome, result_id=receipt, machine_uuid=w.claim_machine_uuid,
           boot_id=w.claim_boot_id, fence=token,
           dispatched_at=w.claim_expires_at-interval '5 minutes',
           settings_version=(SELECT b.settings_version FROM state.boots b WHERE b.id=w.claim_boot_id),
           completed_at=CASE WHEN delay_secs IS NULL OR (failed AND failures>=7) THEN clock_timestamp() END,
           due_at=CASE WHEN delay_secs IS NULL THEN due_at
                       ELSE clock_timestamp()+make_interval(secs=>delay_secs) END,
           failures=failures+failed::int,
           answers=CASE WHEN failed OR delay_secs IS NULL THEN NULL ELSE answers END
     WHERE work_id=wid AND id=item AND generation=revision AND generation<=w.claimed_generation
       AND completed_at IS NULL
       AND (w.actor_kind IN ('turn_guard_label','reply_label','steering_delivery','lesson_proposer') OR NOT EXISTS (
           SELECT 1 FROM state.session_inputs earlier
            WHERE earlier.work_id=wid AND earlier.completed_at IS NULL
              AND (earlier.evidence_seq,earlier.phase,earlier.id)<(picked.evidence_seq,picked.phase,picked.id)));
    accepted := FOUND;
    SELECT min(due_at) INTO next_due FROM state.session_inputs
     WHERE work_id=wid AND completed_at IS NULL;
    UPDATE state.session_work SET
        checkpoint_turn_id=CASE WHEN accepted AND delay_secs IS NULL THEN
            coalesce((SELECT i.turn_id FROM state.session_inputs i WHERE i.id=item),w.checkpoint_turn_id)
            ELSE w.checkpoint_turn_id END,
        processed_generation=CASE WHEN next_due IS NULL AND accepted THEN claimed_generation
                                  ELSE processed_generation END,
        status=CASE WHEN next_due IS NULL AND pending_generation<=claimed_generation THEN 'waiting'
                    ELSE 'pending' END,
        due_at=greatest(next_due,clock_timestamp()),
        retry_reason=CASE WHEN delay_secs IS NOT NULL AND accepted THEN outcome ELSE '' END,
        attempts=CASE WHEN failed AND accepted THEN attempts ELSE 0 END,
        last_result=CASE WHEN accepted AND delay_secs IS NULL THEN outcome ELSE last_result END,
        last_completed_at=CASE WHEN accepted AND delay_secs IS NULL THEN now() ELSE last_completed_at END,
        claim_machine_uuid=NULL, claim_boot_id=NULL, claim_expires_at=NULL, updated_at=now()
     WHERE id=wid;
    RETURN accepted;
END $$;

-- As in 20261231210503, with the rule of claim_input.sql for a used-up allowance: corrections that need
-- a call are held until it opens, and the first one due that needs none is taken.
CREATE OR REPLACE VIEW state.session_work_standing AS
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
proposals AS MATERIALIZED (
    SELECT coalesce((SELECT (c.value #>> '{}')::real FROM config.settings c
                      WHERE c.key = 'judge_lessons.min_confidence'), 0.7::real) AS min_confidence,
           (SELECT p.until_at FROM state.session_resource_pause p
             WHERE p.resource = 'allowance/lesson_proposer' AND p.until_at > now()) AS paused_until
),
inputs AS (
    SELECT w.id AS work_id, w.session_id, w.actor_kind AS actor, w.actor_instance,
           i.id AS input_id, GREATEST(i.failures, w.attempts) AS attempts, w.updated_at,
           GREATEST(i.changed_at, CASE WHEN settle.held AND l.last_active_at < now() - interval '20 hours'
                                       THEN l.last_active_at + interval '20 hours' END) AS changed_at,
           GREATEST(i.due_at, w.due_at, t.judge_next_attempt_at, earlier.done_at,
                    pause.until_at, tries.free_at, CASE WHEN i.needs_call THEN proposals.paused_until END,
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
               WHEN tries.spent OR i.needs_call THEN 'refused/daily_allowance'
               WHEN tries.backoff THEN 'waiting/judge_backoff'
           END AS found
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id = w.session_id
      LEFT JOIN sessions.session_lifecycle l ON l.session_id = w.session_id
     CROSS JOIN proposals
     CROSS JOIN LATERAL (
           SELECT ii.*, held.needs_call
             FROM state.session_inputs ii
            CROSS JOIN LATERAL (
                  SELECT CASE WHEN w.actor_kind = 'lesson_proposer' AND proposals.paused_until IS NOT NULL
                              THEN state.correction_needs_call(ii.source_id, proposals.min_confidence)
                              ELSE false END AS needs_call
                  ) held
            WHERE ii.work_id = w.id AND ii.completed_at IS NULL
            ORDER BY (w.actor_kind = 'lesson_proposer' AND proposals.paused_until IS NOT NULL
                      AND ii.due_at <= now() AND NOT held.needs_call) DESC,
                     (ii.due_at <= now()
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

-- As in 20261231210503, without the steps ended as no_turn in the time from change to result.
CREATE OR REPLACE FUNCTION state.actor_progress(p_from timestamptz, p_to timestamptz)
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
           coalesce(a.actor, a.role), a.outcome LIKE 'refused%'
      FROM llm.call_admissions a
      LEFT JOIN state.session_calls sc ON sc.admission_id = a.id
      LEFT JOIN state.session_inputs i ON i.id = sc.input_id
      LEFT JOIN state.session_work w ON w.id = i.work_id
     WHERE a.call_id IS NULL AND a.created_at >= p_from AND a.created_at < p_to
),
decided AS MATERIALIZED (
    SELECT coalesce(m.actor, r.point) AS actor, r.id, r.created_at, r.point, r.session_id,
           coalesce(r.composed #>> '{verdict,item_id}', r.composed ->> 'item_id') AS item,
           r.question_set_hash, r.state, r.questions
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
                                                    d.question_set_hash) AS alike
              FROM decided d) grouped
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
           CASE WHEN i.result NOT IN ('superseded', 'policy_skip', 'no_turn')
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
