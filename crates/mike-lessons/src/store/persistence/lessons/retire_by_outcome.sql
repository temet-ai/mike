WITH by_session AS (
    SELECT v.lesson_id, v.session_id,
           bool_or(v.followed) AS followed,
           bool_or(v.corrected) AS corrected,
           bool_or(v.disputes AND v.by_hand) AS disputed_by_hand
      FROM memory.lesson_verdicts v
      JOIN memory.lessons l ON l.id = v.lesson_id AND l.retired_at IS NULL AND l.archived_at IS NULL
     WHERE v.of_current_text AND NOT v.let_through AND v.label <> 'not_applicable'
     GROUP BY v.lesson_id, v.session_id
), counts AS (
    SELECT s.lesson_id, count(*) AS judged,
           count(*) FILTER (WHERE s.followed) AS followed,
           count(*) FILTER (WHERE s.followed AND NOT s.corrected) AS helped,
           count(*) FILTER (WHERE s.disputed_by_hand) AS disputed_by_hand,
           count(*) FILTER (WHERE NOT s.followed AND s.corrected) AS said_again,
           count(*) FILTER (WHERE NOT s.followed AND NOT s.corrected) AS ignored
      FROM by_session s
     GROUP BY s.lesson_id
), weighed AS (
    SELECT c.*,
           c.disputed_by_hand > c.helped AS harmful,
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
           'A person confirmed that %s of the %s judged sessions its text was supplied to followed it and were corrected on it; it helped without a correction in %s.',
           d.disputed_by_hand, d.judged, d.helped)
       ELSE format(
           'Followed in %s of the %s judged sessions it was supplied to (%s%%), below the floor of %s%% over at least %s; corrected anyway in %s, ignored in %s.',
           d.followed, d.judged, round(100.0 * d.followed / d.judged), round(100 * $2::numeric),
           $1::bigint, d.said_again, d.ignored) END
  FROM due d
 WHERE l.id = d.lesson_id AND l.retired_at IS NULL
RETURNING l.id
