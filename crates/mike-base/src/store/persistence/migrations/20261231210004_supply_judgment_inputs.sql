CREATE OR REPLACE VIEW memory.supply_judgment_inputs AS
SELECT i.id AS supplied_item_id,
       md5(jsonb_build_array(
           f.built_at, f.max_request_id, f.next_genuine_request_id,
           f.reply_window_segment_ids, ot.reaction,
           (SELECT jsonb_agg(jsonb_build_array(sf.operator_turn_id, sf.built_at, sf.max_request_id)
                            ORDER BY sf.operator_turn_id)
              FROM memory.turn_facts sf
             WHERE sf.operator_turn_id = ANY(f.reply_window_segment_ids))
       )::text) AS source_revision
  FROM memory.supplied_items i
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = ot.id;
