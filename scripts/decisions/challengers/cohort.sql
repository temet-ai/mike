-- psql -XqAt -v ON_ERROR_STOP=1 -v run_id=... . The header counts are the
-- original manifest. A failed proof returns an error and no rows or model.
-- Refuse a comparison on any shortfall, including interrupted exports.
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '5s';
SET LOCAL lock_timeout = '2s';
SET LOCAL timezone = 'UTC';

WITH run AS MATERIALIZED (
    SELECT r.id AS run_id, r.point, r.variant, r.axis, r.finished_at, r.windows,
           r.train_ids, r.calibration_ids, r.test_ids, r.reserved_ids, r.manifest_digest,
           (r.metrics->>'learner_version')::integer AS learner_version,
           r.metrics->'learning_curve'->-1 AS curve, a.model, a.digest AS model_digest
    FROM decisions.learning_runs r
    JOIN decisions.learning_artifacts a
      ON (a.id, a.point, a.variant, a.axis) = (r.artifact_id, r.point, r.variant, r.axis)
    WHERE r.id = :'run_id'::bigint
      AND r.finished_at <= now() AND a.format = 1 AND a.model->>'kind' = 'yes_no'
      AND (r.metrics->>'learner_version')::integer >= 2
      AND coalesce(r.metrics #>> '{context_reader,selected}', 'false') = 'false'
      AND r.metrics->'learning_curve'->-1 @> '{"percent":100,"measured":true}'
), listed AS (
    SELECT part, u.id, u.position
    FROM run r CROSS JOIN LATERAL (
        VALUES ('train', r.train_ids), ('cal', r.calibration_ids), ('test', r.test_ids)
    ) parts(part, ids)
    CROSS JOIN LATERAL unnest(parts.ids) WITH ORDINALITY u(id, position)
), evidence AS MATERIALIZED (
    -- Only the newest evidence from a currently accepted writer and version.
    SELECT e.id, e.point, e.variant, e.axis, e.item_key, e.group_key, e.session_id, e.role,
           e.ask_digest, e.source, e.source_version, e.source_key, e.target, e.features,
           e.decided_at, e.available_at, e.known_at, e.created_at
    FROM decisions.learning_evidence e JOIN run USING (point, variant, axis)
), families AS MATERIALIZED (
    SELECT session_id, decisions.learning_group(session_id) AS family
    FROM (SELECT DISTINCT session_id FROM evidence WHERE session_id IS NOT NULL) sessions
), blocked AS MATERIALIZED (
    SELECT group_key AS key FROM decisions.learning_reserved_groups
    UNION
    SELECT unnest(ARRAY[e.group_key, f.family, 'item:' || e.item_key])
    FROM evidence e LEFT JOIN families f USING (session_id)
    WHERE e.role = 'test_only'
), agreed AS (
    SELECT e.item_key FROM evidence e CROSS JOIN run r
    GROUP BY e.item_key, r.finished_at
    HAVING bool_and(e.role = 'fit') AND min(e.target) = max(e.target)
       AND max(e.created_at) <= r.finished_at AND max(e.known_at) <= r.finished_at
), sources AS (
    SELECT DISTINCT ON (s.source) s.source, s.measured_outcome_version
    FROM decisions.learning_sources s JOIN run r ON s.point = r.point AND s.axis IN (r.axis, '*')
    ORDER BY s.source, s.axis = '*'
), usable AS MATERIALIZED (
    SELECT e.id, e.item_key, e.group_key,
           CASE WHEN e.session_id IS NULL THEN e.group_key ELSE f.family END AS family,
           p.part, p.position, e.features, e.target, e.source, e.source_version,
           coalesce(s.measured_outcome_version = e.source_version, false) AS approved,
           e.known_at, e.decided_at
    FROM listed p JOIN evidence e USING (id)
    JOIN agreed USING (item_key)
    JOIN sources s USING (source)
    LEFT JOIN families f USING (session_id)
    CROSS JOIN run r
    WHERE e.role = 'fit' AND e.target IN ('true','false')
      AND jsonb_typeof(e.features) = 'object' AND e.features <> '{}'
      AND NOT jsonb_path_exists(e.features, '$.* ? (@.type() != "number")')
      AND NOT (e.id = ANY(r.reserved_ids))
      AND NOT EXISTS (
          SELECT FROM blocked b WHERE b.key IN (e.group_key, f.family, 'item:' || e.item_key)
      )
      AND (p.part = 'train' OR e.source NOT IN
           ('session_observation_v1', 'lesson_past_hold', 'blind_check_hard'))
      AND e.known_at >= e.decided_at AND e.known_at <= r.finished_at
      AND CASE p.part
          WHEN 'train' THEN e.known_at < (r.windows->>'calibration_from')::timestamptz
          WHEN 'cal' THEN e.decided_at >= (r.windows->>'calibration_from')::timestamptz
                      AND e.known_at < (r.windows->>'test_from')::timestamptz
          WHEN 'test' THEN e.decided_at >= (r.windows->>'test_from')::timestamptz
          END
      AND decisions.learning_example_stands(e.id)
      AND (e.source <> 'lesson_receipt' OR EXISTS (
          SELECT FROM decisions.lesson_comparison_scope scope
          WHERE scope.id = e.id AND scope.reason IS NULL
      ))
      -- Reopening a turn can precede withdrawal of its old learning example.
      -- Check the newest observation, including unknown or withdrawn states.
      AND (e.source NOT IN ('turn_outcomes_v1','turn_outcomes_read_v1','turn_receipts_v1')
          OR (e.source_key = e.item_key || '/' || e.axis AND e.ask_digest IS NOT NULL AND (
              SELECT d.state = 'settled' AND d.value = e.target AND d.writer = 'code'
                 AND (direct.id > d.id AND direct.state = 'unknown') IS NOT TRUE
                 AND NOT d.withdrawn AND NOT d.assisted AND d.recorded_at <= e.created_at
                 AND d.stated_at = t.closed_at AND d.observed_at = t.closed_at
                 AND (e.variant = 'turn_judge_stop_program_v1') IN
                     (t.opened_by = 'launcher', f.prompt_kind = 'launcher')
                 AND t.tool_call_count > 0 AND t.final_assistant_text <> ''
                 AND EXISTS (
                     SELECT FROM tools.uses u JOIN requests.requests q ON q.id = u.request_id
                     WHERE q.operator_turn_id = t.id AND u.session_id = e.session_id
                       AND q.session_id = e.session_id AND u.created_at <= t.closed_at
                       AND (e.source <> 'turn_receipts_v1' OR q.claude_code_agent_id IS NULL)
                 )
                 AND f.next_state IN ('resolved', 'none_session_settled')
                 AND t.closed_at <= e.decided_at AND e.available_at = e.decided_at
                 AND (t.closed_at = e.decided_at OR EXISTS (
                     SELECT FROM decisions.items i JOIN decisions.opportunities o ON o.id = i.opportunity_id
                     WHERE i.item_key = e.item_key AND i.axis = e.axis AND i.left_out_by IS NULL
                       AND o.point = e.point AND o.variant = e.variant AND o.origin = 'live'
                       AND o.first_asked_at = e.decided_at
                 ))
                 -- An outcome speaks only where the ordinary receipt left the question open.
                 AND CASE WHEN e.source = 'turn_receipts_v1' THEN t.closed_at = e.decided_at ELSE (
                     SELECT z.state = 'unknown' AND z.writer = 'code' AND NOT z.withdrawn
                        AND NOT z.assisted AND z.recorded_at <= e.created_at
                        AND z.observed_at = t.closed_at AND z.stated_at = t.closed_at
                     FROM decisions.evidence z
                     WHERE z.point = e.point AND z.axis = e.axis AND z.item_key = e.item_key
                       AND z.source = 'turn_receipts_v1' AND z.source_key = e.item_key
                       AND z.source_version = 1
                     ORDER BY z.observation DESC LIMIT 1
                 ) END
                 AND jsonb_typeof(d.detail->'tool_uses') = 'array'
                 AND (e.target = 'false' OR jsonb_array_length(d.detail->'tool_uses') > 0)
                 AND NOT EXISTS (
                     SELECT FROM jsonb_array_elements_text(d.detail->'tool_uses') used(id)
                     WHERE NOT EXISTS (
                         SELECT FROM tools.uses u JOIN requests.requests q ON q.id = u.request_id
                         WHERE u.id = used.id::bigint AND u.session_id = e.session_id
                           AND q.session_id = e.session_id AND q.operator_turn_id = t.id
                           AND u.created_at <= t.closed_at
                           AND (e.source <> 'turn_receipts_v1' OR q.claude_code_agent_id IS NULL)
                           AND ((e.source = 'turn_receipts_v1' AND e.axis <> 'check_happened') OR EXISTS (
                               SELECT FROM tools.results a WHERE a.tool_use_id = u.id
                                 AND a.session_id = e.session_id AND a.created_at <= t.closed_at
                           ))
                     )
                 )
              FROM decisions.evidence d
              JOIN memory.operator_turns t ON t.session_id = e.session_id
               AND t.id = (substring(e.item_key FROM '(?:^|/)turn:([0-9]+)(?:/|$)'))::bigint
              JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.session_id = t.session_id
              LEFT JOIN LATERAL (
                  SELECT o.id, o.state FROM decisions.evidence o
                  WHERE e.source = 'turn_outcomes_read_v1'
                    AND o.point = e.point AND o.axis = e.axis AND o.item_key = e.item_key
                    AND o.source = 'turn_outcomes_v1' ORDER BY o.id DESC LIMIT 1
              ) direct ON true
              WHERE d.point = e.point AND d.axis = e.axis AND d.item_key = e.item_key
                AND d.source = e.source AND d.source_key = e.item_key
                AND d.source_version = e.source_version
              ORDER BY d.observation DESC LIMIT 1
          )))
), counts AS (
    SELECT count(DISTINCT id) <> count(*) AS duplicated,
           count(*) FILTER (WHERE part = 'train') AS train,
           count(*) FILTER (WHERE part = 'cal') AS cal,
           count(*) FILTER (WHERE part = 'test') AS test
    FROM usable
), checked AS (
    SELECT CASE
        WHEN cardinality(train_ids) IS DISTINCT FROM (curve->>'cases')::integer
          OR cardinality(test_ids) IS DISTINCT FROM (curve->>'test_cases')::integer
          THEN 'The saved learning curve and manifest have different counts'
        WHEN duplicated THEN 'Duplicate examples in saved manifest'
        WHEN train <> cardinality(train_ids) OR cal <> cardinality(calibration_ids)
          OR test <> cardinality(test_ids)
          THEN format('Evidence no longer eligible (train %s/%s, calibration %s/%s, test %s/%s)',
               train, cardinality(train_ids), cal, cardinality(calibration_ids), test, cardinality(test_ids))
        END AS error
    FROM run CROSS JOIN counts
), output AS (
    SELECT 0 AS seq, 0 AS position,
           jsonb_build_object('error', error, 'run_id', run_id, 'point', point, 'variant', variant, 'axis', axis,
               'model', CASE WHEN error IS NULL THEN model END, 'model_digest', model_digest, 'manifest_digest', manifest_digest,
               'learner_version', learner_version, 'windows', windows, 'finished_at', finished_at,
               'train', cardinality(train_ids), 'cal', cardinality(calibration_ids),
               'test', cardinality(test_ids), 'expected_right', curve->'test_right',
               'expected_loss', curve->'test_log_loss') AS row
    FROM run CROSS JOIN checked
    UNION ALL
    SELECT 0, 0, jsonb_build_object('run_id', :'run_id'::bigint,
                'error', 'No eligible saved binary model and complete learning curve')
    WHERE NOT EXISTS (SELECT FROM run)
    UNION ALL
    SELECT CASE part WHEN 'train' THEN 1 WHEN 'cal' THEN 2 ELSE 3 END AS seq,
           position, to_jsonb(u) - 'position' AS row
    FROM usable u WHERE EXISTS (SELECT FROM checked WHERE error IS NULL)
)
SELECT row FROM output ORDER BY seq, position;

ROLLBACK;
