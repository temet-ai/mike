SELECT s.state,
       CASE WHEN s.state IN ('unknown', 'taken_back') THEN s.why END AS why,
       CASE WHEN s.state IN ('stored', 'taken_back')
            THEN (SELECT w ->> 'answer' FROM jsonb_array_elements(b.offered) w WHERE w ->> 'value' = b.answer) END
           AS answer,
       CASE WHEN s.state = 'stored'
            THEN (SELECT d.record_id FROM decisions.decided_items d WHERE d.item_id = b.item_id) END AS record_id,
       CASE WHEN s.state IN ('stored', 'unknown', 'taken_back') THEN s.said_at END AS at
  FROM decisions.blind_checks b
 CROSS JOIN LATERAL decisions.blind_state(b.id) s
 WHERE b.key = $1
