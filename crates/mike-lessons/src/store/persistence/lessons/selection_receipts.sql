-- Every revision of a lesson receipt that says whether the lesson applied, for a lesson whose text can
-- show both answers (both_ways), or whether it was used, with the time from which it could be known and
-- the time another one took its place. Most lessons can only ever show one of the two; learning from
-- those would teach which kind of lesson it is. A verdict set by hand that says something else ends the
-- receipt, so the supply is then not known. The hand verdict itself is never read as an answer:
-- hand_checked_by is free text, and nothing proves who set it. $1 pins the read.
-- A lesson that an old decision kept back has the id of its item, below zero, as in selection_supplies.sql. Where
-- only a session read whether it applied, applicable is NULL and the three answers of the reading are given.
SELECT g.supplied_item_id AS item_id, g.revision, g.applicable, coalesce(g.both_ways, false) AS both_ways,
       g.verdict, g.available_at, least(g.superseded_at, denied.at) AS superseded_at, g.writer, g.source,
       g.source_key, NULL::boolean AS about_the_work, NULL::boolean AS asked_situation, NULL::boolean AS comes_up
  FROM decisions.lesson_receipt_log g
  LEFT JOIN LATERAL (
       SELECT v.hand_checked_at AS at
         FROM memory.supplied_item_verdicts v
        WHERE v.supplied_item_id = g.supplied_item_id
          AND v.hand_checked_at <= $1
          AND (g.applicable = (v.hand_verdict = 'not_applicable')
               OR CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                                      WHEN 'corrected_anyway' THEN 'ignored'
                                      ELSE v.hand_verdict END <> g.verdict)) denied ON true
 WHERE g.recorded_at <= $1
   AND ((g.both_ways AND g.applicable IS NOT NULL) OR g.verdict IN ('used', 'ignored'))
   AND g.writer IN ('operator', 'git', 'session', 'code')
   AND (denied.at IS NULL OR g.available_at < denied.at)
 UNION ALL
SELECT -g.item_id, g.revision, g.applicable, true, NULL, g.available_at, NULL, g.writer, g.source, g.source_key,
       NULL, NULL, NULL
  FROM decisions.lesson_candidate_receipts g
  JOIN decisions.past_lesson_holds h ON h.item_id = g.item_id
 WHERE g.recorded_at <= $1 AND g.both_ways AND g.applicable IS NOT NULL
 UNION ALL
SELECT -r.item_id, r.revision, NULL, true, NULL, r.known_at, NULL, 'session', 'session_observation_v1',
       'item:' || r.item_id, r.about_the_work, r.asked_situation, r.comes_up
  FROM decisions.lesson_readings r
 WHERE NOT r.is_live AND r.known_at <= $1
