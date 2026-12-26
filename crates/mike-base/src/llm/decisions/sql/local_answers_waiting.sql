-- The turns of the last day that were judged live and that this model has not answered this question
-- about. A turn asked by a program keeps its texts under other keys, so it is not among them.
SELECT r.id AS "record_id!",
       r.state ->> 'operator_request' AS "operator_request!",
       r.state ->> 'assistant_turn_end' AS "assistant_turn_end!",
       r.state ->> 'operator_next_message' AS "operator_next_message!"
  FROM decisions.records r
 WHERE r.point = 'turn_judge'
   AND r.created_at >= now() - interval '24 hours'
   AND r.mode = 'on'
   AND r.outcome = 'ok'
   AND r.applied = 'sent'
   AND r.state ->> 'operator_request' IS NOT NULL
   AND r.state ->> 'assistant_turn_end' IS NOT NULL
   AND r.state ->> 'operator_next_message' IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM decisions.local_answers a
                    WHERE a.record_id = r.id AND a.question = $1 AND a.model = $2)
 ORDER BY r.created_at, r.id
 LIMIT $3
