SELECT i.id, i.request_id, s.session_uuid AS session_id, i.item_kind, i.lesson_id, i.thread_id,
       t.slug AS "thread_slug?", i.card_hash, i.route, i.score, i.chance, i.item_text,
       i.supplied_at, v.verdict AS "verdict?", v.rationale AS "rationale?",
       v.evidence AS "evidence?", v.judged_at AS "judged_at?", v.hand_verdict,
       coalesce((m.value->>'failures')::bigint, 0) AS "judge_failures!",
       m.value->>'last_error' AS "last_judge_error?",
       CASE WHEN jsonb_typeof(m.value) = 'string'
            THEN (m.value #>> '{}')::timestamptz
            ELSE (m.value->>'until')::timestamptz END AS "judge_retry_after?",
       m.value->>'outcome' AS "judge_outcome?"
  FROM sessions.sessions s
  JOIN memory.supplied_items i ON i.session_id = s.id
  LEFT JOIN work.threads t ON t.id = i.thread_id
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
       AND m.kind = 'verdict_deferred' AND m.subkey = i.id::text
 WHERE s.session_uuid = $1
 ORDER BY i.supplied_at, i.id
 LIMIT $2 OFFSET $3
