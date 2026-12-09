-- #626 change B: the turn population reads the session's kind, not memory.turn_facts.session_class,
-- so change C (#721) can drop the column. A turn is real when its session's kind maps to the
-- operator class (interactive or unknown). Same columns, same order.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE VIEW eval.turn_population_v AS
SELECT t.id                                   AS operator_turn_id,
       t.session_id,
       t.project_id,
       t.created_at,
       t.closed_at,
       t.classified_at,
       o.code                                 AS legacy_outcome,
       t.outcome_bundle_id                    AS bundle_id,
       CASE WHEN t.outcome_bundle_id IS NOT NULL THEN 'bundle:' || t.outcome_bundle_id::text
            ELSE 'legacy:' || coalesce(t.judge_model, 'none') || ':'
                           || coalesce(t.judge_rubric_version, 'none')
       END                                    AS bundle_label,
       CASE WHEN b.role IS NOT NULL THEN b.role
            WHEN t.judge_model IS NOT NULL THEN 'turn_judge'
            WHEN o.code = 'unknown' THEN NULL
            WHEN o.code = 'abandoned' AND f.close_cause = 'abort' THEN 'abort_path'
            ELSE 'unattributed'
       END                                    AS writer_role,
       coalesce(sessions.session_class_of(ks.kind) = 'operator' AND f.prompt_kind = 'genuine', false)
         AND sr.claude_code_agent_id IS NULL
         AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                          WHERE x.session_id = t.session_id
                            AND x.withdrawn_at IS NULL
                            AND (x.operator_turn_id IS NULL OR x.operator_turn_id = t.id)) AS is_real,
       (f.next_genuine_request_id IS NOT NULL) AS is_replied,
       f.next_state,
       f.ended_on,
       f.close_cause
  FROM memory.operator_turns t
  JOIN memory.turn_outcomes o ON o.id = t.outcome_id
  LEFT JOIN eval.bundles b ON b.id = t.outcome_bundle_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  LEFT JOIN requests.requests sr ON sr.id = t.start_request_id
  LEFT JOIN sessions.sessions ks ON ks.id = t.session_id
 WHERE t.closed_at IS NOT NULL;

COMMENT ON VIEW eval.turn_population_v IS
    'Closed turns with the JC02 real/replied/settled flags, the label''s bundle and writer role; read by the JC08 rollup and alarms.';
