WITH gold AS (
    SELECT g.turn_id, g.label, CASE WHEN g.is_proven THEN 'operator' ELSE 'review' END AS set_by
      FROM eval.turn_labels_in_force_v g
     WHERE g.turn_id = ANY($1)
       AND g.axis = 'reaction'
), answered AS (
    SELECT f.next_genuine_request_id AS message_id,
           CASE WHEN n.opened_by = 'launcher' THEN 'sent_by_a_program'
                WHEN g.label IS NOT NULL THEN g.label
                WHEN v.id IS NULL OR v.next_genuine_request_id = f.next_genuine_request_id THEN ot.reaction
           END AS reaction,
           CASE WHEN n.opened_by IS DISTINCT FROM 'launcher' THEN g.set_by END AS set_by
      FROM memory.operator_turns ot
      JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
      LEFT JOIN gold g ON g.turn_id = ot.id
      LEFT JOIN memory.turn_verdicts v ON v.id = ot.live_verdict_id
      LEFT JOIN memory.reply_links_v k ON k.message_id = f.next_genuine_request_id
      LEFT JOIN memory.operator_turns n ON n.start_request_id = f.next_genuine_request_id
     WHERE ot.id = ANY($1)
       AND f.next_genuine_request_id IS NOT NULL
       AND k.is_open IS NOT TRUE
       AND ((k.source <> 'order' AND k.turn_id = ot.id)
            OR NOT EXISTS (
                SELECT 1
                  FROM memory.operator_turns later
                 WHERE later.session_id = ot.session_id
                   AND later.start_request_id > ot.start_request_id
                   AND later.start_request_id < f.next_genuine_request_id
                   AND (later.opened_by IS NULL OR later.opened_by IN ('operator', 'launcher'))))
), wanted AS (
    SELECT a.id,
           CASE
               WHEN w.reaction = 'sent_by_a_program' THEN 'clarification'
               WHEN w.reaction = 'corrected' THEN 'correction'
               WHEN w.reaction = 'redirected' THEN 'redirect'
               WHEN w.reaction IN ('accepted', 'unclear') THEN 'clarification'
               WHEN a.kind_source IN ('review', 'operator') THEN coalesce(a.keyword_kind, 'clarification')
               ELSE a.kind
           END AS kind,
           CASE
               WHEN w.reaction = 'sent_by_a_program' THEN 'keyword'
               WHEN w.set_by IS NOT NULL THEN w.set_by
               WHEN w.reaction IN ('corrected', 'redirected', 'accepted', 'unclear') THEN 'judge'
               WHEN a.kind_source IN ('review', 'operator') THEN 'keyword'
               ELSE a.kind_source
           END AS kind_source
      FROM answered w
      JOIN memory.ask_ledger_entries a ON a.request_id = w.message_id
     WHERE a.kind <> 'initial'
)
UPDATE memory.ask_ledger_entries a
   SET kind = w.kind, kind_source = w.kind_source, kind_updated_at = now()
  FROM wanted w
 WHERE a.id = w.id
   AND (a.kind, a.kind_source) IS DISTINCT FROM (w.kind, w.kind_source)
