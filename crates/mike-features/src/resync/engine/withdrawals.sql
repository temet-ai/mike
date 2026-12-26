INSERT INTO requests.diagnostic_withdrawals
       (diagnostic_id, request_id, category, match_start, analyzer, advice, matched_text, match_range,
        other_hits, created_at, withdrawn_at, restored_at)
SELECT coalesce(w.diagnostic_id, nextval(pg_get_serial_sequence('requests.diagnostics', 'id'))),
       w.request_id, w.category, w.match_start, w.analyzer, w.advice, w.matched_text, w.match_range,
       w.other_hits, w.created_at, w.withdrawn_at, w.restored_at
  FROM jsonb_populate_recordset(NULL::requests.diagnostic_withdrawals, $1) w
 WHERE NOT EXISTS (
       SELECT 1
         FROM requests.diagnostic_withdrawals h
        WHERE h.request_id = w.request_id AND h.category = w.category
          AND h.match_start = w.match_start AND h.withdrawn_at = w.withdrawn_at)
