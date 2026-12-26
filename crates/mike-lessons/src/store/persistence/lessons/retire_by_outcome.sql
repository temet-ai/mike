-- Only what the session's own calls settled counts. A model's verdict retires nothing, nor does a check
-- by hand, whose writer is not proven. A supply that a draw may have sent does not count either: its
-- chance is below 1, or unknown on a row that says so. A lesson answers only for its text of today, and
-- blanks do not make another text, because a client puts a lesson on one line.
-- came_back counts on both sides: the session followed the lesson, and the operator corrected the work on
-- what it covers.
WITH by_session AS (
    SELECT i.lesson_id, i.session_id,
           bool_or(v.verdict IN ('used', 'came_back')) AS followed,
           bool_or(v.verdict IN ('corrected_anyway', 'came_back')) AS corrected,
           bool_or(v.verdict = 'came_back') AS disputed
      FROM memory.supplied_items i
      JOIN decisions.independent_supply_verdicts v ON v.supplied_item_id = i.id
      JOIN requests.requests r ON r.id = i.request_id
      JOIN memory.lessons l ON l.id = i.lesson_id AND l.retired_at IS NULL AND l.archived_at IS NULL
     WHERE i.item_kind = 'lesson'
       AND NOT eval.is_excluded(i.session_id, r.operator_turn_id)
       AND (i.chance >= 1 OR (i.chance IS NULL AND i.decision_known IS NULL))
       AND v.verdict <> 'not_applicable'
       AND regexp_replace(btrim(i.item_text), '\s+', ' ', 'g')
           = regexp_replace(btrim(l.text), '\s+', ' ', 'g')
     GROUP BY i.lesson_id, i.session_id
), counts AS (
    SELECT s.lesson_id, count(*) AS judged,
           count(*) FILTER (WHERE s.followed) AS followed,
           count(*) FILTER (WHERE s.followed AND NOT s.corrected) AS helped,
           count(*) FILTER (WHERE s.disputed) AS disputed,
           count(*) FILTER (WHERE NOT s.followed AND s.corrected) AS said_again,
           count(*) FILTER (WHERE NOT s.followed AND NOT s.corrected) AS ignored
      FROM by_session s
     GROUP BY s.lesson_id
), weighed AS (
    SELECT c.*,
           c.disputed > c.helped AS harmful,
           c.judged >= $1::bigint AND c.followed::float8 / c.judged < $2::float8
               AND c.ignored > c.said_again AS unused
      FROM counts c
), due AS (
    SELECT w.*
      FROM weighed w
      JOIN memory.lesson_authors(ARRAY(SELECT lesson_id FROM weighed WHERE harmful OR unused)) a
        ON a.lesson_id = w.lesson_id AND a.author = 'generated'
)
UPDATE memory.lessons l
   SET retired_at = now(), retired_kind = 'outcome',
       retired_reason = CASE WHEN d.harmful THEN format(
           'In %s of the %s judged sessions given its present text, the session followed it and the operator corrected the work on what it covers; followed without a correction in %s.',
           d.disputed, d.judged, d.helped)
       ELSE format(
           'Followed in %s of the %s judged sessions it was supplied to (%s%%), below the floor of %s%% over at least %s; corrected anyway in %s, ignored in %s.',
           d.followed, d.judged, round(100.0 * d.followed / d.judged), round(100 * $2::numeric),
           $1::bigint, d.said_again, d.ignored) END
  FROM due d
 WHERE l.id = d.lesson_id AND l.retired_at IS NULL
RETURNING l.id
