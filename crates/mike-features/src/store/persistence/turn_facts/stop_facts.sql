WITH wanted AS (
    SELECT t.id AS turn_id, t.session_id, t.start_request_id, t.end_request_id,
           t.outcome_evidence_request_id, t.closed_at
      FROM memory.operator_turns t
     WHERE t.id = ANY($1)
), stop AS (
    SELECT c.turn_id,
           CASE WHEN c.answer IS NOT NULL THEN c.request_id END AS stop_request_id,
           CASE WHEN c.stop_reason IS NULL
                     AND EXISTS (SELECT 1 FROM responses.stream_blocks b WHERE b.request_id = c.request_id)
                THEN 'aborted' ELSE c.stop_reason END AS stop_reason
      FROM memory.turn_closings($1) c
), interrupted AS (
    SELECT DISTINCT w.turn_id
      FROM wanted w
      JOIN requests.requests r
        ON r.session_id = w.session_id
       AND r.id > w.start_request_id
       AND r.id <= COALESCE(w.outcome_evidence_request_id, w.end_request_id)
      JOIN requests.turn_origins ro ON ro.id = r.turn_origin_id
                                   AND ro.code IN ('primary', 'primary_first')
     WHERE strpos(r.human_prompt, '[Request interrupted by user') > 0
)
SELECT w.turn_id AS "turn_id!",
       stop.stop_request_id,
       stop.stop_reason,
       (interrupted.turn_id IS NOT NULL) AS "interrupted!",
       CASE
           WHEN w.outcome_evidence_request_id IS NOT NULL THEN 'next_prompt'
           WHEN EXISTS (
                SELECT 1
                  FROM requests.requests ar
                  JOIN requests.errors e ON e.request_id = ar.id
                 WHERE ar.session_id = w.session_id
                   AND ar.completed_at = w.closed_at
                   AND e.message IN ('stream aborted', 'client cancelled')) THEN 'abort'
           ELSE 'idle_reap'
       END AS "close_cause!"
  FROM wanted w
  LEFT JOIN stop ON stop.turn_id = w.turn_id
  LEFT JOIN interrupted ON interrupted.turn_id = w.turn_id
 ORDER BY w.turn_id
