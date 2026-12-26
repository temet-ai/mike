-- Whether the thread card that a decision sent was used. memory.sent_cards proves whose card it is. Labels
-- are never overwritten and a small model's verdict can be given again by a stronger one, so a card is
-- labelled once, by the first verdict that is final: Claude's or code's.
INSERT INTO decisions.outcomes (record_id, label, label_source, evidence, writer)
SELECT DISTINCT ON (r.id) r.id,
       CASE WHEN v.verdict = 'used' THEN 'right' ELSE 'wrong' END,
       'sent_card_verdict',
       jsonb_build_object('supplied_item', c.supplied_item_id, 'verdict', v.verdict),
       decisions.verdict_writer(v.model, false)
  FROM memory.sent_cards c
  CROSS JOIN LATERAL jsonb_array_elements(
           CASE WHEN jsonb_typeof(c.signals) = 'array' THEN c.signals ELSE '[]'::jsonb END
       ) said(sig)
  JOIN decisions.records r
    ON r.id = (said.sig ->> 'decision_record_id')::bigint AND r.point = 'thread_pick'
  JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = c.supplied_item_id
 WHERE c.sent_at >= now() - interval '30 days'
   AND v.hand_verdict IS NULL
   AND decisions.verdict_writer(v.model, false) IN ('claude', 'code', 'session')
   AND NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                    WHERE o.record_id = r.id AND o.label_source = 'sent_card_verdict')
 ORDER BY r.id, c.sent_at, c.keeper_supply_id
ON CONFLICT (record_id, label_source, label) DO NOTHING
