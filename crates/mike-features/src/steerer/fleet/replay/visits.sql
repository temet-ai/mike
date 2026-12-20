WITH judged AS (
    SELECT e.id, e.session_id, e.trigger_request_id, e.operator_turn_id, e.verdict_json,
           count(*) OVER (PARTITION BY e.session_id) AS visits
      FROM steering.evaluations e
      JOIN steering.steerers s ON s.id = e.steerer_id AND s.kind = 'verifier'
     WHERE e.dispatched_at >= $1 AND e.dispatched_at < $2
       AND e.verdict_json->>'judged' = 'true' AND e.trigger_request_id IS NOT NULL
), recorded AS (
    SELECT DISTINCT ON (r.session_id, r.request_id) r.session_id, r.request_id, r.state, r.answers,
           r.usage, r.latency_ms, r.cost_usd::float8 AS cost_usd,
           (r.composed #>> '{verdict,fires}')::boolean AS fires
      FROM decisions.records r
     WHERE r.point = 'steerer_checklist' AND r.outcome = 'ok' AND r.mode = 'on'
       AND r.created_at >= $1 AND r.created_at < $2 + interval '1 hour'
     ORDER BY r.session_id, r.request_id, r.id DESC
)
SELECT j.session_id, j.trigger_request_id AS request_id, j.operator_turn_id AS turn_id,
       j.verdict_json AS verdict, r.state, r.answers, r.usage, r.latency_ms, r.cost_usd, r.fires
  FROM judged j
  LEFT JOIN recorded r ON r.session_id = j.session_id AND r.request_id = j.trigger_request_id
 WHERE j.visits > 1
 ORDER BY j.session_id, j.trigger_request_id, j.id
