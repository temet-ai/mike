WITH recent AS MATERIALIZED (
    SELECT a.id, a.record_id, a.opportunity_id, o.group_key, a.took_ms, a.deadline_ms,
           a.outcome, a.asked_at, a.timing
      FROM decisions.opportunities o
      JOIN decisions.attempts a ON a.opportunity_id = o.id
      LEFT JOIN decisions.snapshots saved ON $7 AND saved.opportunity_id = o.id
     WHERE o.point = $1 AND o.variant = $2 AND o.mode = 'on' AND o.origin = 'live'
       AND a.asked_at >= now() - interval '14 days'
       AND a.role = 'active' AND o.eligibility = 'eligible'
       AND ((NOT $7 AND a.origin = 'fresh')
            OR ($7 AND a.origin IN ('fresh', 'rule') AND a.record_id IS NULL
                AND saved.state IS NOT NULL AND saved.questions IS NOT NULL))
       AND a.answerer_revision = $3 AND a.machine_uuid = $4
       -- A later model-specific draw owns the final delivery for this request.
       -- The earlier choice cannot be timed against its missing delivery.
       AND ($1 <> 'lesson_supply' OR NOT EXISTS (
            SELECT 1
              FROM decisions.attempt_requests original
              JOIN decisions.attempt_requests final ON final.request_id = original.request_id
              JOIN decisions.lesson_draws d ON d.attempt_id = final.attempt_id AND d.stage = 'model_need'
              JOIN decisions.items old ON old.opportunity_id = a.opportunity_id
                                     AND old.item_key = 'lesson:' || d.lesson_id
             WHERE original.attempt_id = a.id))
       AND EXISTS (SELECT 1 FROM decisions.items i
                    WHERE i.opportunity_id = o.id AND i.axis = $5 AND i.left_out_by IS NULL)
     ORDER BY a.asked_at DESC, a.id
     LIMIT 128
), applied AS (
    SELECT a.id AS attempt_id,
           bool_or(e.status IS NULL OR e.status IN ('intended', 'not_delivered')) AS unconfirmed,
           max(coalesce(e.delivered_at, e.decided_at)) AS last_effect
      FROM recent a
      JOIN decisions.items i ON i.opportunity_id = a.opportunity_id
                          AND i.axis = $5 AND i.left_out_by IS NULL
      LEFT JOIN decisions.effects e ON e.attempt_id = a.id AND e.item_id = i.id
     GROUP BY a.id
)
SELECT a.id, a.group_key, a.outcome, a.took_ms, a.deadline_ms, $7 AS direct,
       CASE WHEN NOT $6 THEN CASE WHEN $7 THEN s.state ELSE r.state END END AS state,
       CASE WHEN NOT $6 THEN CASE WHEN $7 THEN s.questions ELSE r.questions END END AS questions,
       CASE WHEN NOT $6 THEN r.answers END AS answers,
       CASE WHEN NOT $6 THEN
           CASE WHEN s.feature_version = 'read_from_the_facts_1' THEN '{}'::jsonb ELSE s.features END
       END AS features,
       CASE WHEN NOT $6 THEN CASE WHEN $7 THEN a.timing ELSE r.usage->'fit_timing' END END AS timing,
       (coalesce(e.unconfirmed, true) OR e.last_effect IS NULL OR
           ($1 = 'lesson_supply' AND NOT coalesce(p.prompt_in_time, false))) AS unconfirmed,
       (extract(epoch FROM (e.last_effect - a.asked_at)) * 1000000)::bigint AS effect_us,
       p.prompt_ms,
       (r.usage->'parts_ms'->>'joined_request_id' IS NOT NULL) AS joined
  FROM recent a
  LEFT JOIN decisions.records r ON r.id = a.record_id
  LEFT JOIN decisions.snapshots s ON s.opportunity_id = a.opportunity_id
  LEFT JOIN applied e ON e.attempt_id = a.id
  LEFT JOIN decisions.lesson_prompt_latency p ON $1 = 'lesson_supply'
       AND p.at_step = ($2 = 'lesson_step_v1') AND p.request_id = CASE
           WHEN (r.usage #>> '{parts_ms,request_id}') ~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$'
           THEN (r.usage #>> '{parts_ms,request_id}')::uuid END
 ORDER BY a.asked_at DESC, a.id
