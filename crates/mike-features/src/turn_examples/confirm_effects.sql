WITH waiting AS MATERIALIZED (
    SELECT e.id, e.attempt_id, e.action, e.consumer, e.decided_at,
           e.effective #>> '{}' AS effective, i.question_key,
           split_part(e.destination, ':', 2)::bigint AS row_id
      FROM decisions.effects e
      JOIN decisions.items i ON i.id = e.item_id
     WHERE e.status = 'intended'
       AND e.consumer IN ('ask_ledger', 'interjections', 'turn_history', 'reply_links')
       AND e.decided_at >= $1
       AND e.effective IS NOT NULL
       AND e.destination ~ '^(request|turn):[0-9]+$'
), held AS (
    SELECT w.id, 'ask_ledger_entry:' || a.id AS receipt, a.judged_at AS written_at,
           coalesce((a.judged_kind = 'correction') = (w.effective = 'true'), false) AS is_ours,
           a.kind || ' by ' || a.kind_source AS holds,
           CASE a.kind_source WHEN 'operator' THEN 'operator' WHEN 'review' THEN 'review_label' END AS changed_by
      FROM waiting w
      JOIN memory.ask_ledger_entries a ON a.request_id = w.row_id
     WHERE w.consumer = 'ask_ledger'
    UNION ALL
    SELECT w.id, 'interjection:' || m.id, m.classified_at,
           m.kind IS NOT DISTINCT FROM w.effective, coalesce(m.kind, 'no kind'), NULL
      FROM waiting w
      JOIN memory.interjections m ON m.request_id = w.row_id
     WHERE w.consumer = 'interjections'
    UNION ALL
    SELECT w.id, 'reply_link:' || k.message_id, r.asked_at,
           r.fitted_as IS NOT DISTINCT FROM w.effective, coalesce(k.says, 'nothing') || ' by ' || k.source,
           CASE WHEN k.source = 'operator' THEN 'operator' END
      FROM waiting w
      JOIN memory.reply_links r ON r.message_id = w.row_id
      JOIN memory.reply_links_v k ON k.message_id = r.message_id
     WHERE w.consumer = 'reply_links'
    UNION ALL
    SELECT w.id, 'turn_verdict:' || v.id, v.created_at,
           h.said IS NOT DISTINCT FROM w.effective, coalesce(h.said, 'nothing'), NULL
      FROM waiting w
      JOIN memory.turn_verdicts v ON v.operator_turn_id = w.row_id
                                 AND v.mode = 'live'
                                 AND w.attempt_id = ANY(v.attempts)
     CROSS JOIN LATERAL (
           SELECT CASE w.question_key
                       WHEN 'reaction' THEN v.reaction
                       WHEN 'finds_fault' THEN (v.reaction = 'corrected')::text
                       WHEN 'delivery' THEN CASE coalesce(v.delivery, v.facts ->> 'delivery')
                                                 WHEN 'shipped' THEN 'delivered'
                                                 ELSE coalesce(v.delivery, v.facts ->> 'delivery') END
                       WHEN 'shipped_irreversibly' THEN v.facts #>> '{shipment,claimed}'
                       WHEN 'backed_by_a_check' THEN v.facts #>> '{check,claimed}'
                       WHEN 'shipment_happened' THEN v.facts #>> ARRAY['shipment', f.kept_as]
                       WHEN 'check_happened' THEN v.facts #>> ARRAY['check', f.kept_as]
                  END AS said
             FROM (SELECT CASE w.action WHEN 'settled_by_receipt' THEN 'happened'
                                        ELSE 'likely' END AS kept_as) f) h
     WHERE w.consumer = 'turn_history'
), settled AS (
    SELECT DISTINCT ON (h.id) h.id, h.receipt, h.written_at, h.is_ours, h.holds, h.changed_by
      FROM held h
      JOIN waiting w ON w.id = h.id
     WHERE h.is_ours OR w.decided_at < now() - interval '1 hour'
     ORDER BY h.id, h.is_ours DESC
)
UPDATE decisions.effects e
   SET status = CASE WHEN s.is_ours THEN 'delivered' ELSE 'not_delivered' END,
       receipt = CASE WHEN s.is_ours THEN s.receipt END,
       deliveries = CASE WHEN s.is_ours THEN 1 ELSE 0 END,
       delivered_at = CASE WHEN s.is_ours
                           THEN greatest(coalesce(s.written_at, e.decided_at), e.decided_at) END,
       failure = CASE WHEN NOT s.is_ours THEN s.receipt || ' holds ' || s.holds END,
       overridden_by = coalesce(s.changed_by, e.overridden_by)
  FROM settled s
 WHERE e.id = s.id
