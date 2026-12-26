-- #717: the counts and situations of a lesson order and hold lessons without any fit. They come from the same
-- receipts, so they are asked the same question before use, and every mike hears of a new exclusion at once.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION memory.lesson_receipts_see_excluded(recorded_until timestamptz, already_known bigint[])
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE COST 10000 AS $$
    WITH RECURSIVE reached AS (
        SELECT x.session_id AS id
          FROM eval.population_exclusions x
         WHERE x.withdrawn_at IS NULL AND x.id <> ALL (already_known)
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
                 FROM given_there i
                 JOIN decisions.lesson_receipt_log g
                   ON g.supplied_item_id = i.id AND g.recorded_at <= recorded_until
                WHERE eval.has_seen_excluded(
                          i.session_id, i.request_id, g.available_at, already_known))
        OR EXISTS (
               SELECT 1
                 FROM written_there w
                 JOIN memory.supplied_items i ON i.lesson_id = w.id AND i.item_kind = 'lesson'
                 JOIN decisions.lesson_receipt_log g
                   ON g.supplied_item_id = i.id AND g.recorded_at <= recorded_until
                WHERE eval.lesson_has_seen_excluded(w.id, already_known))
$$;

COMMENT ON FUNCTION memory.lesson_receipts_see_excluded(timestamptz, bigint[]) IS
    'Whether an exclusion that is not in already_known reaches a lesson receipt recorded until then, by the session that was given the lesson or by where the lesson came from. For anything worked out from those receipts.';

CREATE OR REPLACE FUNCTION memory.lesson_fit_sees_excluded(of_fit bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT memory.lesson_receipts_see_excluded(f.known_at, f.exclusions_known)
      FROM memory.lesson_selection_fits f
     WHERE f.id = of_fit
$$;

CREATE TABLE memory.lesson_receipt_basis (
    only_one         boolean     PRIMARY KEY DEFAULT true CHECK (only_one),
    known_at         timestamptz NOT NULL,
    exclusions_known bigint[]    NOT NULL,
    rebuilt_at       timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE memory.lesson_receipt_basis IS
    'What memory.lesson_receipt_records was worked out from: the newest receipt it could read and the exclusions it already honoured. Written with the records, in one statement. Without a row the records are not used.';

ALTER TABLE memory.lesson_receipt_records
    ADD COLUMN lesson_revision integer NOT NULL DEFAULT 0;

COMMENT ON COLUMN memory.lesson_receipt_records.lesson_revision IS
    'The revision of the lesson whose words the record is about. 0: written before this was kept, and not used.';

CREATE VIEW memory.lesson_records_in_use AS
SELECT r.*
  FROM memory.lesson_receipt_records r
  JOIN memory.lessons l ON l.id = r.lesson_id AND l.revision = r.lesson_revision
 WHERE (SELECT NOT memory.lesson_receipts_see_excluded(b.known_at, b.exclusions_known)
          FROM memory.lesson_receipt_basis b);

COMMENT ON VIEW memory.lesson_records_in_use IS
    'The records that may order lessons now: none while an exclusion they did not know reaches their receipts, and none of a lesson that was reworded since.';

CREATE TRIGGER trg_population_exclusions_config_changed
AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON eval.population_exclusions
FOR EACH STATEMENT EXECUTE FUNCTION config.notify_config_changed();
