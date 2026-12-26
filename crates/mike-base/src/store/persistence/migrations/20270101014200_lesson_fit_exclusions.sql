-- #717: a lesson fit says which exclusions it knew, and is asked before every use whether another one reaches
-- what it learnt from. A time cannot tell: an exclusion can begin before the evidence is read and be there
-- only after it.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_selection_fits
    ADD COLUMN exclusions_known bigint[] NOT NULL DEFAULT '{}';

COMMENT ON COLUMN memory.lesson_selection_fits.exclusions_known IS
    'The rows of eval.population_exclusions in force in the snapshot the evidence was read from, so already honoured by this fit. Any other one in force is new to it.';

DROP FUNCTION eval.has_seen_excluded(bigint, bigint, timestamptz, timestamptz);

CREATE FUNCTION eval.has_seen_excluded(
    of_session bigint, by_request bigint, by_time timestamptz, already_known bigint[] DEFAULT '{}')
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE COST 1000 AS $$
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
           AND x.id <> ALL (already_known)
           AND (t.id IS NULL OR t.start_request_id <= by_request OR t.created_at <= by_time))
$$;

COMMENT ON FUNCTION eval.has_seen_excluded(bigint, bigint, timestamptz, bigint[]) IS
    'Whether something that eval.population_exclusions leaves out had reached this session by that request or time: the session itself, one that it came from without a clear, or a turn of either that had begun. A turn that is gone counts as begun. already_known: exclusions that are not asked about.';

CREATE FUNCTION eval.lesson_has_seen_excluded(of_lesson bigint, already_known bigint[] DEFAULT '{}')
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE COST 1000 AS $$
    SELECT EXISTS (
        SELECT 1
          FROM memory.lessons l
          LEFT JOIN memory.operator_turns t ON t.id = l.source_turn_id
         WHERE l.id = of_lesson
           AND (eval.has_seen_excluded(l.session_id, NULL, l.created_at, already_known)
                OR eval.has_seen_excluded(t.session_id, t.start_request_id, l.created_at, already_known)))
$$;

COMMENT ON FUNCTION eval.lesson_has_seen_excluded(bigint, bigint[]) IS
    'Whether a lesson was written by a session, or from a turn, that something left out had reached by then.';

CREATE FUNCTION memory.lesson_fit_sees_excluded(of_fit bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH RECURSIVE fit AS (
        SELECT f.known_at, f.exclusions_known FROM memory.lesson_selection_fits f WHERE f.id = of_fit
    ), reached AS (
        SELECT x.session_id AS id
          FROM fit
          JOIN eval.population_exclusions x
            ON x.withdrawn_at IS NULL AND x.id <> ALL (fit.exclusions_known)
        UNION
        SELECT s.id
          FROM reached
          JOIN sessions.sessions s ON s.parent_session_id = reached.id
         WHERE s.parent_via IS DISTINCT FROM 'clear'
    ), written_there AS MATERIALIZED (
        SELECT l.id
          FROM reached
          JOIN memory.lessons l ON l.session_id = reached.id
        UNION
        SELECT l.id
          FROM reached
          JOIN memory.operator_turns t ON t.session_id = reached.id
          JOIN memory.lessons l ON l.source_turn_id = t.id
    ), given_there AS MATERIALIZED (
        SELECT i.id, i.session_id, i.request_id
          FROM reached
          JOIN memory.supplied_items i ON i.session_id = reached.id AND i.item_kind = 'lesson'
    )
    SELECT EXISTS (
               SELECT 1
                 FROM fit
                 JOIN given_there i ON true
                 JOIN decisions.lesson_receipt_log g
                   ON g.supplied_item_id = i.id AND g.recorded_at <= fit.known_at
                WHERE eval.has_seen_excluded(
                          i.session_id, i.request_id, g.available_at, fit.exclusions_known))
        OR EXISTS (
               SELECT 1
                 FROM fit
                 JOIN written_there w ON eval.lesson_has_seen_excluded(w.id, fit.exclusions_known)
                 JOIN memory.supplied_items i ON i.lesson_id = w.id AND i.item_kind = 'lesson'
                 JOIN decisions.lesson_receipt_log g
                   ON g.supplied_item_id = i.id AND g.recorded_at <= fit.known_at)
$$;

COMMENT ON FUNCTION memory.lesson_fit_sees_excluded(bigint) IS
    'Whether an exclusion this fit did not know reaches a receipt it could have read, by the session that was given the lesson or by where the lesson came from. The cases a fit lists can all still stand: one that was only part of a lesson''s history is in no list. Asked when a fit is stored, whenever it is loaded and at every pass.';
