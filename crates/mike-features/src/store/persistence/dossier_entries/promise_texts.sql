SELECT d.id AS entry_id, d.data -> 'span' AS "span?",
       COALESCE(t.final_assistant_text, '') AS "final_text!", f.text_spans
  FROM unnest($1::bigint[]) AS rebuilt(turn_id)
  JOIN memory.dossier_entries d ON d.kind = 'promise' AND d.dedup_key = 'turn:' || rebuilt.turn_id
  JOIN memory.operator_turns t ON t.id = rebuilt.turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = rebuilt.turn_id
