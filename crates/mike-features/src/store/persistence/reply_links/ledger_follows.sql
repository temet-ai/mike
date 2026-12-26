UPDATE memory.ask_ledger_entries a
   SET kind = CASE WHEN k.is_open THEN coalesce(a.keyword_kind, 'clarification') ELSE 'clarification' END,
       kind_source = 'keyword', kind_updated_at = now()
  FROM memory.reply_links_v k
 WHERE k.message_id = a.request_id
   AND a.kind IN ('correction', 'redirect')
   AND ((k.is_open AND a.kind_source = 'judge')
        OR (NOT k.is_open AND k.says = 'neither' AND a.kind_source IN ('judge', 'keyword', 'review')))
