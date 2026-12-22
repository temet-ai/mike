-- The turn_guard_label job is gone with the turn guard, so nothing queues it, ranks it or shows it.
-- The functions keep their signatures: builds that are still running use them too. Each is as its
-- last migration wrote it, without the guard's part. Open guard label work is closed as retired;
-- finished work stays as it was recorded.
SET LOCAL lock_timeout = '2s';

DROP TRIGGER session_verdict_label ON session_judges.verdicts;
DROP TRIGGER scoped_guard_label ON steering.evaluations;

CREATE OR REPLACE FUNCTION state.turn_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.closed_at IS NOT NULL AND NEW.closed_at > now()-interval '30 days' THEN
        IF TG_OP='INSERT' OR OLD.closed_at IS DISTINCT FROM NEW.closed_at
            OR (OLD.user_prompt,OLD.final_assistant_text) IS DISTINCT FROM (NEW.user_prompt,NEW.final_assistant_text) THEN
            PERFORM state.queue_session_input(NEW.session_id,'turn_judge','closed',NEW.id,NEW.id,NULL,now());
            PERFORM state.queue_session_input(NEW.session_id,'session_judge','digest',0,NEW.id,NULL,now());
        END IF;
        IF NEW.judge_queued_at IS NOT NULL AND (TG_OP='INSERT' OR OLD.judge_queued_at IS NULL) THEN
            PERFORM state.queue_session_input(NEW.session_id,'turn_judge','facts',NEW.id,NEW.id,NULL,now());
        END IF;
        IF NEW.live_verdict_id IS NOT NULL AND (TG_OP='INSERT' OR
            (OLD.live_verdict_id,OLD.reaction) IS DISTINCT FROM (NEW.live_verdict_id,NEW.reaction)) THEN
            PERFORM state.queue_session_input(NEW.session_id,'lesson_proposer','correction',NEW.live_verdict_id,NEW.id,NULL,now());
        END IF;
    END IF;
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION state.facts_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.prompt_kind='genuine' AND NEW.next_state IN ('resolved','none_session_settled'))
       OR (TG_OP='UPDATE' AND OLD.prompt_kind='genuine' AND OLD.next_state IN ('resolved','none_session_settled')) THEN
        PERFORM state.queue_session_input(NEW.session_id,'turn_judge','facts',NEW.operator_turn_id,
            NEW.operator_turn_id,NULL,now());
        PERFORM state.queue_session_input(NEW.session_id,'session_judge','digest',0,NEW.operator_turn_id,NULL,now());
    END IF;
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION state.session_label_input() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_TABLE_NAME='evaluations' THEN
        IF NEW.status <> 'dispatched' AND NEW.operator_turn_id IS NOT NULL
            AND NEW.intervention_uuid IS NOT NULL THEN
            PERFORM state.queue_session_input(NEW.session_id,'reply_label','reply',i.id,
                NEW.operator_turn_id,NULL,CASE WHEN i.delivered_request_id IS NOT NULL THEN now()+interval '10 minutes'
                                           WHEN i.reverted_at IS NOT NULL THEN now() ELSE i.expires_at END)
              FROM steering.interventions i WHERE i.uuid=NEW.intervention_uuid
                AND (i.delivered_request_id IS NOT NULL OR i.expires_at IS NOT NULL OR i.reverted_at IS NOT NULL);
        END IF;
    ELSE
        PERFORM state.queue_session_input(NEW.session_id,'reply_label','reply',NEW.id,NEW.operator_turn_id,NULL,
            CASE WHEN NEW.reverted_at IS NOT NULL THEN now() ELSE now()+interval '10 minutes' END);
    END IF;
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION state.queue_session_input(
    sid bigint, actor text, event_name text, source bigint, turn_ref bigint,
    request_ref bigint, deadline timestamptz, instance text DEFAULT 'default',
    rank_order bigint DEFAULT 0
) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    wid bigint;
    gen bigint;
    closed timestamptz;
    first_request bigint;
BEGIN
    IF actor IN ('turn_judge','session_judge') AND EXISTS (
        SELECT 1 FROM sessions.sessions s WHERE s.id=sid AND NOT state.judged_kind(s.kind)
    ) THEN
        RETURN;
    END IF;
    IF turn_ref IS NOT NULL THEN
        SELECT closed_at,start_request_id INTO closed,first_request
          FROM memory.operator_turns WHERE id=turn_ref;
    END IF;
    INSERT INTO state.session_work AS w
        (session_id,actor_kind,actor_instance,purpose,input_turn_id,input_closed_at,due_at)
    VALUES (sid,actor,instance,
        CASE actor WHEN 'fleet_steerer' THEN 'steering' WHEN 'lesson_proposer' THEN 'corrections'
             WHEN 'reply_label' THEN 'outcomes' ELSE 'live' END,
        turn_ref,closed,deadline)
    ON CONFLICT(session_id,actor_kind,actor_instance,purpose) DO UPDATE SET
        pending_generation=w.pending_generation+1, updated_at=now(),
        status=CASE WHEN w.status='running' THEN 'running' ELSE 'pending' END,
        input_changed_at=clock_timestamp(), input_turn_id=turn_ref,input_closed_at=closed,
        attempts=CASE WHEN w.status='running' THEN w.attempts ELSE 0 END,
        due_at=CASE WHEN w.status='waiting' OR w.status='failed' THEN deadline
                    ELSE LEAST(w.due_at,deadline) END
    RETURNING id,pending_generation INTO wid,gen;

    IF actor='fleet_steerer' THEN
        UPDATE state.session_inputs SET completed_at=clock_timestamp(),result='superseded'
         WHERE work_id=wid AND event='quiescence' AND request_id<request_ref AND completed_at IS NULL;
    END IF;
    INSERT INTO state.session_inputs AS i
        (work_id,generation,event,source_id,turn_id,request_id,due_at,precedence,evidence_seq)
    VALUES (wid,gen,event_name,source,turn_ref,request_ref,deadline,rank_order,
            coalesce(request_ref,first_request,source))
    ON CONFLICT(work_id,event,source_id) WHERE completed_at IS NULL DO UPDATE SET
        generation=gen, changed_at=clock_timestamp(), failures=0, turn_id=turn_ref,
        request_id=request_ref, due_at=deadline, precedence=rank_order;
END $$;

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
       AND (w.actor_kind IN ('reply_label','steering_delivery','lesson_proposer') OR NOT EXISTS (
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

CREATE OR REPLACE VIEW state.session_work_standing AS
WITH actors (actor, worker) AS (
    VALUES ('turn_judge', 'session_job:turn_judge'),
           ('session_judge', 'session_job:session_judge'),
           ('steering_intake', 'session_job:steering_intake'),
           ('fleet_steerer', 'session_job:fleet_steerer'),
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
                      OR (w.actor_kind <> 'reply_label'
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

CREATE OR REPLACE VIEW state.actor_work AS
WITH actors (actor, position) AS (
    VALUES ('turn_judge', 1), ('session_judge', 2), ('judge_effect', 3), ('steering_intake', 4),
           ('fleet_steerer', 5), ('steering_delivery', 6), ('reply_label', 7),
           ('lesson_proposer', 8), ('roster_side_call', 9),
           ('supply_verdict', 10), ('supply_verdict_history', 11),
           ('knowledge_catalog', 12), ('knowledge_checkout', 13), ('knowledge_collect', 14)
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

UPDATE state.session_inputs i
   SET completed_at = clock_timestamp(), result = 'retired', answers = NULL
  FROM state.session_work w
 WHERE w.id = i.work_id AND w.actor_kind = 'turn_guard_label' AND i.completed_at IS NULL;

UPDATE state.session_work
   SET status = 'waiting', processed_generation = pending_generation, retry_reason = '',
       claim_machine_uuid = NULL, claim_boot_id = NULL, claim_expires_at = NULL, updated_at = now()
 WHERE actor_kind = 'turn_guard_label' AND status <> 'waiting';
