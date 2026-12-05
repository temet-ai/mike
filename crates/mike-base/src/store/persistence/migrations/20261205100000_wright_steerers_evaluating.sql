-- The turn guard and the verifier are the two steerers that catch a session saying "done" before its
-- own check ran. On 20 Nov 2026 a session soft-deleted both through DELETE /api/steerers/{id}; nothing
-- noticed, and for 14 days no turn was judged. One problem per steerer kind that is missing, deleted,
-- disabled, or wrote no evaluation while operator turns kept closing, so the gap shows in Wright's
-- queue within one window. Reads recent operator turns through idx_operator_turns_closed_at and their
-- evaluations through idx_evaluations_operator_turn_id.
SET LOCAL lock_timeout = '10s';

INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, impact) VALUES
('steerers_evaluating', 'workers', 'regular',
 'The turn guard and the verifier exist, are enabled and not deleted, and each judges turns: while operator turns keep closing, each writes steering evaluations within the window.',
 'sql',
 $q$WITH want(kind) AS (VALUES ('turn_guard'), ('verifier')),
steerer AS (
    SELECT w.kind, s.id, s.enabled, s.deleted_at
      FROM want w
      LEFT JOIN LATERAL (
            SELECT st.id, st.enabled, st.deleted_at
              FROM steering.steerers st
             WHERE st.kind = w.kind
             ORDER BY (st.deleted_at IS NULL) DESC, st.enabled DESC, st.id
             LIMIT 1
      ) s ON true
),
recent AS (
    SELECT t.id
      FROM memory.operator_turns t
     WHERE t.closed_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
),
closed AS (
    SELECT count(*) AS turns FROM recent
),
judged AS (
    SELECT e.steerer_id, count(*) AS evaluations, max(e.dispatched_at) AS newest
      FROM recent
      JOIN steering.evaluations e ON e.operator_turn_id = recent.id
     GROUP BY e.steerer_id
)
SELECT 'steering'::text AS scope,
       (steerer.kind || CASE
            WHEN steerer.id IS NULL THEN ' has no steerer row'
            WHEN steerer.deleted_at IS NOT NULL THEN ' is deleted'
            WHEN NOT steerer.enabled THEN ' is disabled'
            ELSE ' judged no turn' END)::text AS resource,
       jsonb_build_object(
           'steerer_id', steerer.id,
           'deleted_at', steerer.deleted_at,
           'enabled', steerer.enabled,
           'operator_turns_closed', closed.turns,
           'evaluations', coalesce(judged.evaluations, 0),
           'newest_evaluation', judged.newest,
           'window_hours', ($1->>'window_hours')::int) AS evidence
  FROM steerer
 CROSS JOIN closed
  LEFT JOIN judged ON judged.steerer_id = steerer.id
 WHERE steerer.id IS NULL
    OR steerer.deleted_at IS NOT NULL
    OR NOT steerer.enabled
    OR (coalesce(judged.evaluations, 0) = 0 AND closed.turns >= ($1->>'min_turns')::int)$q$,
 '{"window_hours": 6, "min_turns": 20}', 9)
ON CONFLICT (name) DO UPDATE
   SET cadence = EXCLUDED.cadence,
       query = EXCLUDED.query,
       expects = EXCLUDED.expects,
       params = EXCLUDED.params || wright.checks.params,
       updated_at = now();
