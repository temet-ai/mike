-- Queues what is derived from the text of the turns ($1) that lost or gained requests to be built
-- again: chunks, facts and search rows. A turn's ending goes. Its prompt has not changed, and
-- assigned patterns and pattern candidates point at that row, so it stays and is marked: the search
-- worker, which builds a turn's rows only while it has none, builds a marked turn's once more.
WITH chunks AS (
    UPDATE memory.operator_turns SET embedded_at = NULL WHERE id = ANY($1::bigint[])
), facts AS (
    UPDATE memory.turn_facts SET max_request_id = 0 WHERE operator_turn_id = ANY($1::bigint[])
), prompts AS (
    UPDATE memory.semantic_items
       SET data = data || '{"build_again": true}'
     WHERE operator_turn_id = ANY($1::bigint[]) AND kind = 'turn_prompt'
)
DELETE FROM memory.semantic_items
 WHERE operator_turn_id = ANY($1::bigint[]) AND kind = 'turn_ending'
