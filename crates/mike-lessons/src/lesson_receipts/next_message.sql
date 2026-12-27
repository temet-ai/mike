-- The lessons that reached a session and the operator's own next message, with the prompt before it. $1: since
-- when. Only a message that he typed counts, answering a turn that he asked for. A message far longer than one a
-- person types is a paste and is left out. went_against: the session ran what the lesson bans, or came to the
-- lesson's own moment without what it orders. An order that was only not carried out yet is no sign of that: the
-- operator may just be naming the next step.
SELECT i.id AS item_id, i.item_text, coalesce(asked.user_prompt, '') AS prompt, said.id AS next_turn_id,
       said.user_prompt AS next_message, greatest(g.available_at, said.created_at) AS available_at,
       coalesce(g.verdict = 'ignored', false) OR coalesce(g.unsettled = 'adherence_unknown', false) AS went_against
  FROM memory.supplied_items i
  JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
  JOIN requests.requests q ON q.id = i.request_id
  JOIN memory.operator_turns asked ON asked.id = q.operator_turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = asked.id
  JOIN requests.requests next ON next.id = f.next_genuine_request_id
  JOIN memory.operator_turns said ON said.id = next.operator_turn_id
  JOIN memory.turn_facts of_next ON of_next.operator_turn_id = said.id
 WHERE i.supplied_at >= $1::timestamptz
   AND i.item_kind = 'lesson' AND i.route <> 'standing'
   AND g.exposed_at IS NOT NULL
   AND f.prompt_kind = 'genuine' AND f.next_state = 'resolved'
   AND of_next.prompt_kind = 'genuine' AND said.opened_by = 'operator'
   AND length(said.user_prompt) BETWEEN 1 AND 4000
 ORDER BY i.id
