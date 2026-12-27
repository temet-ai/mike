-- When the planner pulls up this LATERAL query, each reference to now.digest
-- reads the origin again, including its text and exclusion checks. OFFSET 0
-- keeps one result per origin for this check. Every later check reads it anew.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION decisions.learning_example_stands(of_example bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.learning_examples e
         WHERE e.id = of_example
           AND (e.session_id IS NULL OR decisions.learning_session_stands(e.session_id))
           AND NOT EXISTS (
                 SELECT 1
                   FROM jsonb_to_recordset(e.origins) AS o (kind text, id text, digest text)
                  CROSS JOIN LATERAL (
                      SELECT decisions.learning_origin_now(o.kind, o.id) AS digest
                      OFFSET 0
                  ) now
                  WHERE now.digest IS NULL OR now.digest <> coalesce(o.digest, now.digest)))
$$;
