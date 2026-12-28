WITH refused AS (
    SELECT DISTINCT ON (r.request_id)
           r.request_id, r.operator_turn_id, r.error, a.asked_at
      FROM decisions.records r
      JOIN decisions.attempts a ON a.record_id = r.id
     WHERE r.point = 'correction_classifier'
       AND r.question_set = 'correction_classifier_interjection_v3'
       AND r.created_at >= now()-interval '3 days'
       AND r.request_id = ANY(ARRAY(SELECT DISTINCT request_id FROM decisions.records WHERE point='correction_classifier' AND question_set='correction_classifier_interjection_v3' AND created_at >= now()-interval '3 days' LIMIT 1000))
       AND r.outcome = 'schema_error'
       AND r.error IS NOT NULL
       AND a.answerer_revision = 'local/qwen3-4b-decisions-2+2f3e86e1c52a91f3'
     ORDER BY r.request_id, r.id DESC)
SELECT f.request_id, f.error
  FROM refused f
 WHERE NOT true
    OR NOT EXISTS (
           SELECT 1
             FROM memory.operator_turns t
             JOIN memory.operator_turn_chunks c ON c.turn_id = t.id
            WHERE (t.id = f.operator_turn_id
                   OR t.start_request_id = f.request_id)
              AND c.embedded_at > f.asked_at);
