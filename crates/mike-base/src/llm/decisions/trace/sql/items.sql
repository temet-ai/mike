INSERT INTO decisions.items
       (opportunity_id, question_key, axis, item_key, item_revision, position, target_type, options,
        question_hash, left_out_by, score, session_id, operator_turn_id, request_id, group_key)
SELECT (e.opportunity ->> 'id')::uuid, i.question_key, i.axis, i.item_key, i.item_revision,
       i.position, i.target_type, nullif(i.options, 'null'::jsonb), i.question_hash, i.left_out_by,
       i.score, i.session_id, i.operator_turn_id, i.request_id, i.group_key
  FROM jsonb_to_recordset($1) AS e(opportunity jsonb)
 CROSS JOIN LATERAL jsonb_to_recordset(e.opportunity -> 'items') AS i(
       question_key text, axis text, item_key text, item_revision text, position integer,
       target_type text, options jsonb, question_hash text, left_out_by text, score double precision,
       session_id bigint, operator_turn_id bigint, request_id bigint, group_key text)
ON CONFLICT (opportunity_id, question_key) DO NOTHING
