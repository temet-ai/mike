-- Queues what is derived from the text of the turns ($1) that lost or gained requests to be built
-- again: chunks, facts and search rows. The search worker builds a turn's rows only while it has
-- none, so the prompt's row goes with the ending's, except where an assigned pattern rests on it.
WITH chunks AS (
    UPDATE memory.operator_turns SET embedded_at = NULL WHERE id = ANY($1::bigint[])
), facts AS (
    UPDATE memory.turn_facts SET max_request_id = 0 WHERE operator_turn_id = ANY($1::bigint[])
)
DELETE FROM memory.semantic_items i
 WHERE i.operator_turn_id = ANY($1::bigint[])
   AND (i.kind = 'turn_ending'
        OR (i.kind = 'turn_prompt'
            AND NOT EXISTS (
                SELECT 1 FROM memory.pattern_assignments a WHERE a.correction_item_id = i.id)))
