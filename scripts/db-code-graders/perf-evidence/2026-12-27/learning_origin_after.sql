SELECT count(*) FROM (
    SELECT session_id,origins FROM decisions.learning_examples
    WHERE point='turn_judge' AND NOT withdrawn ORDER BY id DESC LIMIT 360
) e
WHERE (e.session_id IS NULL OR decisions.learning_session_stands(e.session_id))
  AND NOT EXISTS (
       SELECT 1
         FROM jsonb_to_recordset(e.origins) AS o (kind text, id text, digest text)
        CROSS JOIN LATERAL (SELECT decisions.learning_origin_now(o.kind, o.id) AS digest OFFSET 0) now
        WHERE now.digest IS NULL OR now.digest <> coalesce(o.digest, now.digest))
