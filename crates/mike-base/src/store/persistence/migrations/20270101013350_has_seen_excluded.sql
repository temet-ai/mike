-- #717: a turn that is left out must not reach learning through a later turn either. What a session does
-- later rests on everything it was shown before: the earlier ask and answer, the vectors of the last turns
-- and the numbers a decision kept. eval.is_excluded asks about one turn; this asks about all that came
-- before.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION eval.has_seen_excluded(
    of_session bigint, by_request bigint, by_time timestamptz, newer_than timestamptz DEFAULT '-infinity')
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH RECURSIVE line AS (
        SELECT of_session AS id
        UNION
        SELECT s.parent_session_id
          FROM line
          JOIN sessions.sessions s ON s.id = line.id
         WHERE s.parent_session_id IS NOT NULL AND s.parent_via IS DISTINCT FROM 'clear'
    )
    SELECT EXISTS (
        SELECT 1
          FROM line
          JOIN eval.population_exclusions x ON x.session_id = line.id
          LEFT JOIN memory.operator_turns t ON t.id = x.operator_turn_id
         WHERE x.withdrawn_at IS NULL
           AND x.created_at > newer_than
           AND (t.id IS NULL OR t.start_request_id <= by_request OR t.created_at <= by_time))
$$;

COMMENT ON FUNCTION eval.has_seen_excluded(bigint, bigint, timestamptz, timestamptz) IS
    'Whether something that eval.population_exclusions leaves out had reached this session by that request or time: the session itself, one that it came from without a clear, or a turn of either that had begun. A turn that is gone counts as begun. newer_than: only exclusions made after it.';
