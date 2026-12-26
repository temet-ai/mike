SELECT turn.id AS "turn_id!",
       said.answer AS "answer!"
  FROM unnest($1::bigint[]) AS turn(id)
 CROSS JOIN LATERAL (
       SELECT string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) AS answer
         FROM requests.requests q
         JOIN requests.turn_origins o ON o.id = q.turn_origin_id
         JOIN responses.stream_blocks b ON b.request_id = q.id
         JOIN responses.stream_block_types bt ON bt.id = b.block_type_id
        WHERE q.operator_turn_id = turn.id
          AND o.code NOT LIKE '%sidecar'
          AND bt.code = 'text'
          AND (b.phase IS NULL OR b.phase = 'final_answer')
          AND btrim(b.content) <> ''
        GROUP BY q.id
        ORDER BY q.id DESC
        LIMIT 1) said
