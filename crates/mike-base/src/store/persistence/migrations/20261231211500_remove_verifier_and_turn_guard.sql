-- tether's verifier replaced mike's verifier, its criteria writer and the turn guard on 22 December
-- 2026. Their code is gone, so the rows that only configured them go: the two steerers, the guard's
-- question policies, the turn_guard toggle, their settings and the Wright check that watched them.
--
-- What they recorded stays: steering.evaluations and steering.interventions of both steerers,
-- steering.question_promotions, steering.guard_thresholds, memory.acceptance_criteria and
-- memory.acceptance_criteria_maps. A steerer with such rows is marked deleted instead, and a policy
-- with promotions stays, because those rows refer to them.
--
-- The commit message check and the rule check left their notes through the turn guard's steerer. They
-- get a steerer of their own, turn-notes, which starts as the guard's was: on or off, with the same
-- mode, authority and model, and with the enrolments of the sessions active in the last week, since a
-- session is only enrolled when it starts.
SET LOCAL lock_timeout = '10s';

ALTER TABLE steering.steerers
    DROP CONSTRAINT steerers_kind_check,
    ADD CONSTRAINT steerers_kind_check
        CHECK (kind IN ('refocus', 'memory_keeper', 'verifier', 'turn_guard', 'turn_notes'));

INSERT INTO agents.agents (name, description)
SELECT 'turn-notes-steerer',
       'Turn notes steerer - checks the turn''s commit message and the project''s rules when a turn ends'
 WHERE NOT EXISTS (SELECT 1 FROM agents.agents WHERE lower(name) = 'turn-notes-steerer');

INSERT INTO steering.steerers
    (name, display_name, description, kind, agent_id, authority_id, default_mode_id, model, priority,
     enabled, trigger_point, invocation, auto_enrol, config, project_id)
SELECT 'turn-notes',
       'Turn notes',
       'When a turn ends, checks a commit''s message against its diff and the turn against the '
       'project''s AGENTS.md and CLAUDE.md rules, and leaves a note when one of them does not hold. '
       'The commit_message and rule_check decision points switch each check on.',
       'turn_notes', a.id, g.authority_id, g.default_mode_id, g.model, g.priority,
       g.enabled AND g.deleted_at IS NULL, 'turn_end', 'every_turn', g.auto_enrol, '{}'::jsonb,
       g.project_id
  FROM (SELECT * FROM steering.steerers
         WHERE kind = 'turn_guard'
         ORDER BY (deleted_at IS NULL) DESC, id
         LIMIT 1) g
  JOIN agents.agents a ON lower(a.name) = 'turn-notes-steerer';

INSERT INTO steering.enrolments
    (session_id, steerer_id, mode_id, authority_id, enrolled_at, enrolled_by, disenrolled_at)
SELECT e.session_id, n.id, e.mode_id, e.authority_id, e.enrolled_at, e.enrolled_by, e.disenrolled_at
  FROM steering.steerers g
  JOIN steering.enrolments e ON e.steerer_id = g.id
  JOIN sessions.session_lifecycle l ON l.session_id = e.session_id
                                   AND l.last_active_at > now() - interval '7 days'
  JOIN steering.steerers n ON n.kind = 'turn_notes'
 WHERE g.kind = 'turn_guard' AND g.deleted_at IS NULL;

DELETE FROM steering.question_policies p
 WHERE NOT EXISTS (SELECT 1 FROM steering.question_promotions c WHERE c.policy_id = p.id);

DELETE FROM steering.steerers s
 WHERE s.kind IN ('verifier', 'turn_guard')
   AND NOT EXISTS (SELECT 1 FROM steering.evaluations e WHERE e.steerer_id = s.id)
   AND NOT EXISTS (SELECT 1 FROM steering.interventions i WHERE i.steerer_id = s.id)
   AND NOT EXISTS (SELECT 1 FROM steering.guard_thresholds t WHERE t.steerer_id = s.id)
   AND NOT EXISTS (SELECT 1 FROM steering.question_policies p WHERE p.steerer_id = s.id);

UPDATE steering.steerers
   SET enabled = false, deleted_at = now(), updated_at = now()
 WHERE kind IN ('verifier', 'turn_guard') AND deleted_at IS NULL;

DELETE FROM agents.agents a
 WHERE lower(a.name) IN ('verifier-steerer', 'turn-guard-steerer')
   AND NOT EXISTS (SELECT 1 FROM steering.steerers s WHERE s.agent_id = a.id)
   AND NOT EXISTS (SELECT 1 FROM agents.dispatches d WHERE d.agent_id = a.id);

DELETE FROM config.feature_toggles WHERE key = 'turn_guard';

CREATE TEMP TABLE removed_settings (key text PRIMARY KEY) ON COMMIT DROP;
INSERT INTO removed_settings (key) VALUES
    ('decisions.criteria_contract.mode'), ('decisions.criteria_source.mode'),
    ('decisions.ended_on.mode'), ('decisions.step_class.mode'),
    ('decisions.steerer_checklist.mode'), ('decisions.turn_guard.hold_below'),
    ('decisions.turn_guard.mode'), ('decisions.verifier_precheck.mode'),
    ('decisions.wake_recheck.mode'), ('directives.proposer.min_confirmed'),
    ('guard.calibration.input_mode'), ('guard.calibration.min_labelled'),
    ('guard.calibration.window_days'), ('guard.threshold.allow_lowering_for_wake'),
    ('guard.threshold.weight.next_message'), ('guard.threshold.weight.session_end'),
    ('semantic.relapse_evidence'), ('steerer.intake_criteria.input_budget'),
    ('steerer.turn_guard.auto_demote'), ('steerer.turn_guard.fleet_seats'),
    ('steerer.turn_guard.holdback_pct'), ('steerer.turn_guard.label_live_passes'),
    ('steerer.turn_guard.max_calls_per_day'), ('steerer.turn_guard.max_label_calls_per_day'),
    ('steerer.turn_guard.recall_sample_pct'), ('steerer.turn_guard.wake_cap_per_session_hour'),
    ('steerer.turn_guard.wake_grace_relapse_secs'), ('steerer.turn_guard.wake_grace_wait_secs'),
    ('steerer.turn_guard.wrong_wake_ceiling_per_week'), ('steerer.verifier.input_budget');
DELETE FROM config.settings s USING removed_settings r WHERE s.key = r.key;
DELETE FROM config.machine_settings s USING removed_settings r WHERE s.key = r.key;

DELETE FROM wright.investigations i
 WHERE i.problem_id IN (SELECT p.id FROM wright.problems p WHERE p.check_name = 'steerers_evaluating')
    OR i.followup_id IN (SELECT f.id FROM wright.followups f WHERE f.check_name = 'steerers_evaluating');
DELETE FROM wright.followups WHERE check_name = 'steerers_evaluating';
DELETE FROM wright.inbox WHERE check_name = 'steerers_evaluating';
DELETE FROM wright.remedies WHERE check_name = 'steerers_evaluating';
DELETE FROM wright.checks WHERE name = 'steerers_evaluating';

UPDATE wright.checks
   SET params = jsonb_set(params, '{actors}', (
           SELECT jsonb_agg(actor.name ORDER BY actor.place)
             FROM jsonb_array_elements_text(params -> 'actors') WITH ORDINALITY AS actor (name, place)
            WHERE actor.name NOT IN ('criteria_contract', 'ended_on', 'steerer_checklist', 'step_class',
                                     'criteria_source', 'verifier_precheck', 'turn_guard_precheck',
                                     'turn_guard', 'turn_guard_label', 'wake_recheck'))),
       updated_at = now()
 WHERE name = 'calls_without_session';

UPDATE wright.checks
   SET expects = 'No steerer LLM call in the last hours ran for a steerer that was disabled or deleted at the time',
       query = $q$WITH calls AS (
    SELECT c.id, c.created_at, c.latency_ms, c.steerer_id,
           COALESCE(st.name, 'steerer ' || c.steerer_id || ' (row gone)') AS steerer_name, st.kind,
           COALESCE(st.deleted_at, st.updated_at) AS disabled_at
      FROM llm.calls c
      LEFT JOIN steering.steerers st ON st.id = c.steerer_id
     WHERE c.role = 'steerer'
       AND c.created_at >= now() - make_interval(hours => ($1->>'hours')::int)
       AND c.steerer_id IS NOT NULL
       AND NOT COALESCE(st.enabled AND st.deleted_at IS NULL, false)
       AND c.created_at >= COALESCE(st.deleted_at, st.updated_at, '-infinity'::timestamptz)
)
SELECT 'steerer'::text AS scope,
       c.steerer_name AS resource,
       jsonb_build_object(
           'steerer_id', min(c.steerer_id),
           'kind', min(c.kind),
           'disabled_at', min(c.disabled_at),
           'window_hours', ($1->>'hours')::int,
           'calls', count(*),
           'latency_seconds', round(sum(COALESCE(c.latency_ms, 0)) / 1000.0, 1),
           'first_call', min(c.created_at),
           'last_call', max(c.created_at),
           'last_call_id', max(c.id)
       ) AS evidence
  FROM calls c
 GROUP BY c.steerer_name
HAVING max(c.created_at) >= now() - make_interval(mins => ($1->>'recent_minutes')::int)
 ORDER BY count(*) DESC, c.steerer_name
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'steering_work_without_reader';

UPDATE eval.alarms
   SET cleared_at = now()
 WHERE cleared_at IS NULL
   AND (kind IN ('steer_question_eligible', 'steer_holdback_harm', 'steer_wrong_wake_ceiling')
        OR (kind = 'steer_question_demoted' AND subject NOT LIKE 'steerer/%'));

DROP VIEW steering.eir_timing_v;
DROP VIEW steering.verifier_rate_v;

DROP INDEX steering.idx_evaluations_unlabelled_shadow;
DROP INDEX steering.idx_evaluations_unlabelled_holdback;
DROP INDEX steering.idx_evaluations_unlabelled_live_pass;
DROP INDEX steering.idx_evaluations_unlabelled_precheck_held;
DROP INDEX steering.idx_evaluations_arm;
DROP INDEX steering.idx_evaluations_arm_anchor;
DROP INDEX steering.idx_evaluations_reach_due;
DROP INDEX steering.idx_evaluations_admitted_turn;
DROP INDEX steering.idx_interventions_wake_due;
DROP INDEX steering.idx_interventions_wake_delivering;

COMMENT ON TABLE steering.evaluations IS
    'Every evaluation attempt of a steerer past its invocation gate (dispatched, then resolved_pass or '
    'resolved_correction), live or shadow. steering.interventions still records live fires only. Rows of '
    'the removed verifier and turn guard stay as history: question, arm, holdback_draw, '
    'arm_anchor_turn_id, due_at and reach_at_due are only set on the guard''s.';
COMMENT ON COLUMN steering.evaluations.verdict_json IS
    'The whole verdict the steerer''s model returned, or why nothing was judged. NULL until resolved, and '
    'NULL when steerer.retain_pass_verdicts is off.';
COMMENT ON COLUMN steering.evaluations.confidence IS
    'Confidence in [0.0, 1.0] the model gave its verdict. NULL until resolved.';
COMMENT ON COLUMN steering.evaluations.reason IS
    'The model''s own reason for its verdict. NULL until resolved.';
COMMENT ON COLUMN steering.evaluations.question IS
    'The question of a removed turn guard row. NULL on every other row.';
COMMENT ON COLUMN steering.interventions.deliver_after IS
    'History: when a wake of the removed turn guard was due for a push. Nothing writes it.';
COMMENT ON COLUMN steering.interventions.wake_state IS
    'History: what became of a wake of the removed turn guard. Nothing writes it.';
COMMENT ON COLUMN steering.interventions.delivery_channel IS
    'append: the note waits for the session''s next request and is never pushed. NULL: it is delivered '
    'when the steerer fires. wake was the removed turn guard''s.';
COMMENT ON TABLE steering.question_policies IS
    'History: the removed turn guard''s questions that had a promotion. Nothing reads or writes it.';
COMMENT ON TABLE steering.question_promotions IS
    'History: every mode change of a question of the removed turn guard. Nothing reads or writes it.';
COMMENT ON COLUMN steering.guard_thresholds.question IS
    'fire for a threshold on the confidence of every fire of the steerer steerer_id names. The other '
    'values are questions of the removed turn guard.';
COMMENT ON TABLE memory.acceptance_criteria_maps IS
    'History: one version of a session''s acceptance criteria, written by the removed criteria writer '
    '(#152). Nothing reads or writes it.';
COMMENT ON TABLE memory.acceptance_criteria IS
    'History: one criterion of a map in memory.acceptance_criteria_maps. Nothing reads or writes it.';
