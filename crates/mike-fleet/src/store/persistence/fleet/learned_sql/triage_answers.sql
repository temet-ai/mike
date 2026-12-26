SELECT DISTINCT ON (r.check_receipt_id)
       r.check_receipt_id AS "receipt!",
       r.composed -> 'verdict' ->> 'triage' AS "answer!"
  FROM decisions.records r
 WHERE r.point = 'fleet_triage'
   AND r.mode = 'on'
   AND r.question_set = $2
   AND r.check_receipt_id = ANY ($1)
   AND r.composed -> 'verdict' ->> 'triage' IS NOT NULL
 ORDER BY r.check_receipt_id, r.id DESC
