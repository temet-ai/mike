SELECT d.item_key, d.group_key, d.decided_at, d.state ->> 'screen_tail' AS screen,
       decisions.acted_on(d.question, d.effective) AS incumbent,
       d.state ->> 'signature' AS signature
  FROM decisions.decided_items d
 WHERE d.point = 'blocked_dialog'
   AND d.axis = 'which'
   AND (d.eligibility = 'eligible' OR (d.eligibility = 'settled_by_rule' AND d.state ? 'signature'))
   AND d.decided_at >= $1
   AND d.state ->> 'screen_tail' IS NOT NULL
 ORDER BY d.item_id
