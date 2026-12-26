-- Every revision of a lesson receipt that says whether the lesson applied, for a lesson whose text can
-- show both answers (both_ways), or whether it was used, with the time from which it could be known and
-- the time another one took its place. Most lessons can only ever show one of the two; learning from
-- those would teach which kind of lesson it is. A verdict set by hand that says something else ends the
-- receipt, so the supply is then not known. The hand verdict itself is never read as an answer:
-- hand_checked_by is free text, and nothing proves who set it. $1 pins the read.
SELECT g.supplied_item_id AS item_id, g.revision, g.applicable, coalesce(g.both_ways, false) AS both_ways,
       g.verdict, g.available_at, least(g.superseded_at, denied.at) AS superseded_at, g.writer, g.source,
       g.source_key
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
