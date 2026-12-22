SELECT count(*) FILTER (WHERE v.question_set IS NOT NULL AND v.question_set <> ALL($1::text[])
           AND v.hand_verdict IS NULL) AS "pending!",
       count(*) FILTER (WHERE m.value->>'purpose' = 'history'
           AND m.value->>'outcome' = 'unsure') AS "unresolved!",
       count(*) FILTER (WHERE m.value->>'purpose' = 'history'
           AND coalesce((m.value->>'failures')::int, 0) > 0) AS "failing!",
       count(*) FILTER (WHERE m.value->>'purpose' = 'history'
           AND m.value->>'outcome' = 'settled') AS "settled!"
  FROM memory.supplied_item_verdicts v
  JOIN memory.supplied_items i ON i.id = v.supplied_item_id
  JOIN sessions.sessions s ON s.id = i.session_id
  LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
       AND m.kind = 'verdict_deferred' AND m.subkey = i.id::text
