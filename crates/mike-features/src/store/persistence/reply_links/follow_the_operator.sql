WITH said AS (
    SELECT DISTINCT ON (o.request_id) o.request_id AS message_id, b.id AS check_id, b.answer
      FROM decisions.blind_checks b
      JOIN decisions.items i ON i.id = b.item_id AND i.question_key = 'answers_turn'
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = 'correction_classifier'
     WHERE b.answer IN ('the_later_exchange', 'the_earlier_exchange', 'neither')
       AND decisions.blind_proof_stands(b.proof)
     ORDER BY o.request_id, b.answered_at DESC, b.id DESC
), wanted AS (
    SELECT k.message_id, s.check_id, s.answer, v.says AS said_before
      FROM memory.reply_links k
      JOIN memory.reply_links_v v ON v.message_id = k.message_id
      LEFT JOIN said s ON s.message_id = k.message_id
     WHERE (s.message_id IS NOT NULL OR k.said_as IS NOT NULL)
       AND (k.said_as, k.said_by_check) IS DISTINCT FROM (s.answer, s.check_id)
)
UPDATE memory.reply_links k
   SET said_as = w.answer, said_by_check = w.check_id,
       changed_at = CASE WHEN w.said_before IS DISTINCT FROM
                              coalesce(w.answer,
                                       CASE WHEN k.open_because IS NOT NULL THEN k.fitted_as END,
                                       k.read_as)
                         THEN $1 ELSE k.changed_at END
  FROM wanted w
 WHERE k.message_id = w.message_id
