SELECT i.item_kind, i.route,
       count(*) AS "supplied!",
       coalesce(sum(octet_length(i.item_text)), 0)::bigint AS "bytes!",
       count(v.supplied_item_id) AS "judged!",
       count(*) FILTER (WHERE v.verdict = 'used') AS "used!",
       count(*) FILTER (WHERE v.verdict IN ('corrected_anyway', 'came_back')) AS "corrected_anyway!",
       count(*) FILTER (WHERE v.verdict IN ('ignored', 'not_applicable')) AS "ignored!",
       coalesce(sum(octet_length(i.item_text))
                    FILTER (WHERE v.verdict IN ('ignored', 'not_applicable')), 0)::bigint
           AS "bytes_ignored!",
       count(*) FILTER (WHERE coalesce((m.value->>'failures')::int, 0) > 0) AS "failing!",
       count(*) FILTER (WHERE m.value->>'outcome' = 'unsure') AS "unresolved!",
       count(*) FILTER (WHERE v.question_set IS NOT NULL AND v.hand_verdict IS NULL
           AND v.question_set <> ALL($2::text[])) AS "historical_pending!"
  FROM memory.supplied_items i
  JOIN sessions.sessions s ON s.id = i.session_id
  LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
       AND m.kind = 'verdict_deferred' AND m.subkey = i.id::text
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
 WHERE i.supplied_at >= $1
 GROUP BY i.item_kind, i.route
 ORDER BY i.item_kind, i.route
