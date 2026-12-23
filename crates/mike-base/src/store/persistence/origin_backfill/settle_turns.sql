-- Sets where the turns that were cut ($1, first cut at $2) and the new ones ($3, cut from $4) end.
-- A turn ends when the next one starts; the last of a session ends when the turn it came from did,
-- or with its last request. Agents' requests never moved a turn's end. A cut turn is queued for
-- embedding again, because its text is shorter.
WITH cut AS (
    SELECT c.turn_id, c.first_cut_id, opener.created_at AS cut_at, last.id AS end_request_id
      FROM unnest($1::bigint[], $2::bigint[]) AS c(turn_id, first_cut_id)
      JOIN requests.requests opener ON opener.id = c.first_cut_id
      JOIN memory.operator_turns t ON t.id = c.turn_id
      LEFT JOIN LATERAL (
           SELECT r.id
             FROM requests.requests r
             JOIN requests.turn_origins ro ON ro.id = r.turn_origin_id
            WHERE r.operator_turn_id = c.turn_id
              AND r.id >= t.start_request_id
              AND r.id < c.first_cut_id
              AND r.claude_code_agent_id IS NULL
              AND ro.code NOT IN ('subagent', 'workflow_subagent')
            ORDER BY r.id DESC
            LIMIT 1
      ) last ON TRUE
), shortened AS (
    UPDATE memory.operator_turns t
       SET end_request_id = coalesce(cut.end_request_id, t.start_request_id),
           closed_at = least(t.closed_at, cut.cut_at),
           outcome_evidence_request_id = cut.first_cut_id,
           embedded_at = NULL
      FROM cut
     WHERE t.id = cut.turn_id
    RETURNING t.id, old.closed_at AS was_closed_at
), opened AS (
    SELECT o.turn_id, last.id AS end_request_id,
           coalesce(next_start.created_at,
                    greatest(s.was_closed_at, coalesce(last.completed_at, last.created_at))) AS closed_at
      FROM unnest($3::bigint[], $4::bigint[]) AS o(turn_id, from_turn_id)
      JOIN memory.operator_turns t ON t.id = o.turn_id
      LEFT JOIN requests.requests next_start ON next_start.id = t.outcome_evidence_request_id
      LEFT JOIN shortened s ON s.id = o.from_turn_id
     CROSS JOIN LATERAL (
           SELECT r.id, r.created_at, r.completed_at
             FROM requests.requests r
             JOIN requests.turn_origins ro ON ro.id = r.turn_origin_id
            WHERE r.operator_turn_id = o.turn_id
              AND r.claude_code_agent_id IS NULL
              AND ro.code NOT IN ('subagent', 'workflow_subagent')
            ORDER BY r.id DESC
            LIMIT 1
     ) last
)
UPDATE memory.operator_turns t
   SET end_request_id = opened.end_request_id,
       closed_at = opened.closed_at,
       classified_at = opened.closed_at
  FROM opened
 WHERE t.id = opened.turn_id
