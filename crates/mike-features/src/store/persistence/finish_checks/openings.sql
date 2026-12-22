SELECT t.id AS turn_id,
       r.last_user_message AS opening,
       said.answer,
       f.finish_check AS recorded
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  JOIN requests.requests r ON r.id = t.start_request_id
  LEFT JOIN LATERAL (
       SELECT string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) AS answer
         FROM requests.requests q
         JOIN requests.turn_origins o ON o.id = q.turn_origin_id
         JOIN responses.stream_blocks b ON b.request_id = q.id
         JOIN responses.stream_block_types bt ON bt.id = b.block_type_id
        WHERE q.operator_turn_id = t.id
          AND o.code NOT LIKE '%sidecar'
          AND bt.code = 'text'
          AND btrim(b.content) <> ''
        GROUP BY q.id
        ORDER BY q.id DESC
        LIMIT 1) said ON true
 WHERE t.session_id = ANY($1)
   AND t.closed_at >= $3
   AND strpos(r.last_user_message, $2) > 0
 ORDER BY t.id
