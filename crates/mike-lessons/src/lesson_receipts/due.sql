-- The supplied items whose window has closed and that have no receipt of a current source, or whose
-- turn was read again or that the operator judged since, or whose receipt rests on a push or commit that is no
-- longer proven to be this session's. The window is the turn that carried the item and
-- the machine turns after it, up to the operator's next message. The model saw the item in the first
-- complete request that held it: the one that carried it, or, where that one failed, a later one of the
-- same agent with the very message that holds the item. What the proxy adds is in no stored message, so
-- there only the carrier counts, as it does for an item without a mark of its own. An item whose window never closes
-- is given up after 14 days. Held lessons that went out anyway come first, then the newest.
-- A receipt of version 2 says what version 3 would, unless the lesson speaks of running a command. Only those are
-- read again, not every old one.
WITH known AS MATERIALIZED (
    SELECT i.id, i.item_kind, i.item_text, i.request_id, i.session_id, i.supplied_at, i.thread_id, i.route,
           CASE i.item_kind WHEN 'lesson' THEN '\[lesson:' || i.lesson_id || '[] ]'
                            WHEN 'card' THEN '\[keeper:' || i.card_hash || '\]' END AS marked,
           i.chance, g.checked_at, g.source, v.hand_verdict,
           coalesce(v.hand_checked_at > g.checked_at, false)
               OR (g.evidence ? 'change_event' AND NOT EXISTS (
                   SELECT 1 FROM decisions.proven_git_moves m
                    WHERE m.event_id = (g.evidence ->> 'change_event')::bigint
                      AND m.session_id = i.session_id)) AS judged_since, version.is_older
      FROM memory.supplied_items i
      LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
      LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
     CROSS JOIN LATERAL (
           SELECT CASE WHEN g.source = ANY ($3::text[]) THEN false
                       WHEN g.source IN ('lesson_action_v2', 'lesson_moment_v2')
                       THEN i.item_text ~* '\m(re-?running|running|run|calling|call)\s+(`|\S*scripts/)'
                       ELSE true END AS is_older) version
     WHERE i.supplied_at < $2::timestamptz
       AND ($4::bigint[] IS NULL OR i.id = ANY ($4::bigint[]))
       AND (g.supplied_item_id IS NULL
            OR version.is_older
            OR v.hand_checked_at > g.checked_at
            OR g.evidence ? 'change_event'
            OR i.supplied_at > $2::timestamptz - interval '14 days')
),
windows AS (
    SELECT k.*, r.claude_code_agent_id AS agent, r.operator_turn_id AS turn_id,
           array_append(coalesce(f.reply_window_segment_ids, '{}'), r.operator_turn_id) AS turns,
           ot.closed_at IS NOT NULL AND f.next_state <> 'pending' AND segments.open = 0
               AND greatest(ot.closed_at, segments.closed_at) < $2::timestamptz AS closed,
           greatest(ot.closed_at, segments.closed_at) AS closed_at,
           greatest(f.built_at, segments.built_at) AS built_at
      FROM known k
      JOIN requests.requests r ON r.id = k.request_id
      LEFT JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
     CROSS JOIN LATERAL (
           SELECT count(*) FILTER (WHERE st.closed_at IS NULL) AS open,
                  max(st.closed_at) AS closed_at, max(sf.built_at) AS built_at
             FROM memory.operator_turns st
             LEFT JOIN memory.turn_facts sf ON sf.operator_turn_id = st.id
            WHERE st.id = ANY (f.reply_window_segment_ids)) segments
),
due AS (
    SELECT w.* FROM windows w
     WHERE (coalesce(w.closed, false) OR w.supplied_at < $2::timestamptz - interval '14 days')
       AND (w.checked_at IS NULL OR w.is_older OR w.built_at > w.checked_at
            OR w.judged_since)
     ORDER BY coalesce(w.chance, 1) < 1 DESC, w.supplied_at DESC, w.id DESC
     LIMIT $1::bigint
)
SELECT d.id AS item_id, d.item_kind, d.item_text, t.slug, d.session_id, d.request_id, d.agent,
       coalesce(d.turn_id, 0) AS turn_id, array_remove(d.turns, NULL) AS turns,
       coalesce(d.closed, false) AS closed,
       CASE WHEN d.closed THEN d.closed_at ELSE d.supplied_at + interval '14 days' END AS closed_at,
       seen.request_id AS seen_in, seen.at AS exposed_at, coalesce(answered.unfinished, 0) AS unfinished,
       d.hand_verdict
  FROM due d
  LEFT JOIN work.threads t ON t.id = d.thread_id
  JOIN requests.requests carrier ON carrier.id = d.request_id
  JOIN requests.statuses ended ON ended.id = carrier.status_id
  LEFT JOIN LATERAL (
       SELECT had.message_id
         FROM requests.messages had
         JOIN messages.messages said ON said.id = had.message_id
        WHERE ended.code <> 'complete' AND d.route <> 'proxy'
          AND had.request_id = d.request_id AND said.body::text ~ d.marked
        ORDER BY had.ord DESC
        LIMIT 1) holds ON true
  LEFT JOIN LATERAL (
       SELECT q.id, q.created_at
         FROM requests.requests q
         JOIN requests.statuses st ON st.id = q.status_id AND st.code = 'complete'
        WHERE holds.message_id IS NOT NULL
          AND q.operator_turn_id = ANY (d.turns) AND q.id > d.request_id
          AND q.claude_code_agent_id IS NOT DISTINCT FROM d.agent
          AND EXISTS (SELECT 1 FROM requests.messages kept
                       WHERE kept.request_id = q.id AND kept.message_id = holds.message_id)
        ORDER BY q.id
        LIMIT 1) retry ON true
 CROSS JOIN LATERAL (
       SELECT CASE WHEN ended.code = 'complete' THEN carrier.id ELSE retry.id END AS request_id,
              CASE WHEN ended.code = 'complete' THEN carrier.created_at ELSE retry.created_at END AS at) seen
  LEFT JOIN LATERAL (
       SELECT count(*) FILTER (WHERE st.code <> 'complete') AS unfinished
         FROM requests.requests q
         JOIN requests.statuses st ON st.id = q.status_id
         JOIN requests.turn_origins o ON o.id = q.turn_origin_id
        WHERE q.operator_turn_id = ANY (d.turns) AND q.id >= seen.request_id
          AND o.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')) answered ON true
