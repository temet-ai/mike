WITH said AS (
    SELECT b.turn_id, b.request_id, b.seq_ord, b.origin,
           CASE WHEN b.origin LIKE '%sidecar' THEN 0 ELSE char_length(b.content) END AS n
      FROM memory.turn_text_blocks($1) b
), placed AS (
    SELECT said.turn_id, said.request_id, said.seq_ord, said.origin, said.n,
           GREATEST(sum(CASE WHEN said.n > 0 THEN said.n + 2 ELSE 0 END) OVER w - 2, 0) AS end_off,
           row_number() OVER (PARTITION BY said.turn_id
                              ORDER BY said.request_id DESC, said.seq_ord DESC) AS rn_desc,
           CASE WHEN said.origin = lag(said.origin) OVER w THEN 0 ELSE 1 END AS run_start
      FROM said
    WINDOW w AS (PARTITION BY said.turn_id ORDER BY said.request_id, said.seq_ord)
), runs AS (
    SELECT placed.turn_id, placed.request_id, placed.origin, placed.n, placed.end_off, placed.rn_desc,
           sum(placed.run_start) OVER (PARTITION BY placed.turn_id
                                       ORDER BY placed.request_id, placed.seq_ord) AS run_no
      FROM placed
), spans AS (
    SELECT turn_id, run_no, origin,
           min(end_off - n) AS start_off, max(end_off) AS end_off,
           min(request_id) AS first_request_id, max(request_id) AS last_request_id
      FROM runs
     GROUP BY turn_id, run_no, origin
), span_json AS (
    SELECT turn_id,
           jsonb_agg(jsonb_build_object(
               'origin', origin, 'start', start_off, 'end', end_off,
               'first_request_id', first_request_id, 'last_request_id', last_request_id
           ) ORDER BY run_no) AS spans
      FROM spans
     GROUP BY turn_id
), agg AS (
    SELECT turn_id,
           max(end_off) AS text_chars,
           max(origin) FILTER (WHERE rn_desc = 1) AS last_text_origin
      FROM runs
     GROUP BY turn_id
)
SELECT t.id AS turn_id,
       COALESCE(agg.text_chars, 0)::int AS "text_chars!",
       COALESCE(agg.text_chars, 0)::int AS "text_cut_at!",
       agg.last_text_origin,
       COALESCE(span_json.spans, '[]'::jsonb) AS "text_spans!",
       (COALESCE(x.content, '') = COALESCE(t.final_assistant_text, '')) AS "consistent!"
  FROM memory.operator_turns t
  LEFT JOIN memory.turn_texts($1) x ON x.turn_id = t.id
  LEFT JOIN agg ON agg.turn_id = t.id
  LEFT JOIN span_json ON span_json.turn_id = t.id
 WHERE t.id = ANY($1)
 ORDER BY t.id
