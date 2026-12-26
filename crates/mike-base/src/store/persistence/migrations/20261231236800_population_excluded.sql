-- #718: one place that says whether a session, or one turn of it, is kept out of what mike learns and
-- measures: evaluation batches, scratch projects and probes. An exclusion that was withdrawn no longer counts.
CREATE OR REPLACE FUNCTION eval.is_excluded(session bigint, turn bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (SELECT 1 FROM eval.population_exclusions x
                    WHERE x.session_id = $1 AND x.withdrawn_at IS NULL
                      AND (x.operator_turn_id IS NULL OR x.operator_turn_id = $2))
$$;

COMMENT ON FUNCTION eval.is_excluded(bigint, bigint) IS
    'Whether eval.population_exclusions keeps this turn out: by an exclusion of its whole session, or of the turn itself. With NULL for the turn only an exclusion of the whole session counts.';
