WITH asked AS (
    SELECT p.turn_id, p.message_id, t.session_id, t.start_request_id, t.user_prompt,
           t.opened_by
      FROM unnest($1::bigint[], $2::bigint[]) AS p(turn_id, message_id)
      JOIN memory.operator_turns t ON t.id = p.turn_id
), later AS (
    SELECT a.turn_id, count(*) AS turns, max(o.id) AS last_turn_id
      FROM asked a
      JOIN memory.operator_turns o
        ON o.session_id = a.session_id
       AND o.start_request_id > a.start_request_id
       AND o.start_request_id < a.message_id
     GROUP BY a.turn_id
), earlier AS (
    SELECT DISTINCT ON (a.turn_id) a.turn_id, o.id AS earlier_turn_id, o.user_prompt
      FROM asked a
      JOIN memory.operator_turns o
        ON o.session_id = a.session_id
       AND o.start_request_id < a.start_request_id
       AND (o.opened_by IS NULL OR o.opened_by IN ('operator', 'launcher'))
     ORDER BY a.turn_id, o.start_request_id DESC
), before AS (
    SELECT DISTINCT ON (a.turn_id) a.turn_id, o.id AS before_turn_id
      FROM asked a
      JOIN memory.operator_turns o
        ON o.session_id = a.session_id AND o.start_request_id < a.start_request_id
     ORDER BY a.turn_id, o.start_request_id DESC
), beside AS (
    SELECT turn_id, last_turn_id AS beside_id FROM later
    UNION SELECT turn_id, earlier_turn_id FROM earlier
    UNION SELECT turn_id, before_turn_id FROM before
), kept AS (
    SELECT b.turn_id, b.beside_id
      FROM beside b
      JOIN asked a ON a.turn_id = b.turn_id
     WHERE NOT eval.is_excluded(a.session_id, b.beside_id)
), said AS (
    SELECT x.turn_id, x.answer, x.missing, x.last_words
      FROM memory.turn_closings(ARRAY(SELECT turn_id FROM asked
                               UNION SELECT beside_id FROM kept)) x
)
SELECT a.turn_id, a.message_id, n.id AS message_turn_id, a.opened_by AS asked_by,
       n.opened_by AS message_by,
       coalesce(a.user_prompt, '') AS request,
       own.answer AS answer, own.missing, own.last_words,
       e.earlier_turn_id, CASE WHEN ke.beside_id IS NOT NULL THEN e.user_prompt END AS earlier_request,
       b.before_turn_id, bs.answer AS answer_before,
       coalesce(l.turns, 0)::int AS later_turns, l.last_turn_id AS later_turn_id,
       ls.answer AS later_answer,
       coalesce(k.is_open AND k.open_because = 'typed_ahead', false) AS may_overlap,
       coalesce(k.is_open, false) AS is_open,
       eval.is_excluded(a.session_id, a.turn_id) OR eval.is_excluded(a.session_id, n.id) AS is_left_out,
       a.message_id IS NULL AND EXISTS (
           SELECT 1
             FROM memory.reply_links_v x
            WHERE x.later_turn_id = a.turn_id
              AND x.turn_id IS DISTINCT FROM a.turn_id) AS reply_is_elsewhere
  FROM asked a
  LEFT JOIN memory.operator_turns n ON n.start_request_id = a.message_id
  LEFT JOIN later l ON l.turn_id = a.turn_id
  LEFT JOIN earlier e ON e.turn_id = a.turn_id
  LEFT JOIN before b ON b.turn_id = a.turn_id
  LEFT JOIN kept ke ON ke.turn_id = a.turn_id AND ke.beside_id = e.earlier_turn_id
  LEFT JOIN kept kl ON kl.turn_id = a.turn_id AND kl.beside_id = l.last_turn_id
  LEFT JOIN kept kb ON kb.turn_id = a.turn_id AND kb.beside_id = b.before_turn_id
  LEFT JOIN said own ON own.turn_id = a.turn_id
  LEFT JOIN said ls ON ls.turn_id = kl.beside_id
  LEFT JOIN said bs ON bs.turn_id = kb.beside_id
  LEFT JOIN memory.reply_links_v k ON k.message_id = a.message_id
 ORDER BY a.turn_id
