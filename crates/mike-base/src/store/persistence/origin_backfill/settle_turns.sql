-- Ends the turns that were cut ($1) where their first cut ($2) was typed, and sets the last request
-- of those and of the other turns that changed ($3). Agents' requests never moved a turn's end. A
-- turn that a migration opened carries the migration's date as created_at, which is after its end.
WITH bounds AS (
    SELECT c.turn_id, c.first_cut_id
      FROM unnest($1::bigint[], $2::bigint[]) AS c(turn_id, first_cut_id)
    UNION ALL
    SELECT turn_id, NULL FROM unnest($3::bigint[]) AS n(turn_id)
), settled AS (
    SELECT b.turn_id, b.first_cut_id, cut.created_at AS cut_at, last.id AS end_request_id
      FROM bounds b
      JOIN memory.operator_turns t ON t.id = b.turn_id
      LEFT JOIN requests.requests cut ON cut.id = b.first_cut_id
      LEFT JOIN LATERAL (
           SELECT r.id
             FROM requests.requests r
             JOIN requests.turn_origins ro ON ro.id = r.turn_origin_id
            WHERE r.operator_turn_id = b.turn_id
              AND r.id >= t.start_request_id
              AND r.claude_code_agent_id IS NULL
              AND ro.code NOT IN ('subagent', 'workflow_subagent')
            ORDER BY r.id DESC
            LIMIT 1
      ) last ON TRUE
)
UPDATE memory.operator_turns t
   SET end_request_id = CASE WHEN s.end_request_id IS NOT NULL THEN s.end_request_id
                             WHEN s.first_cut_id IS NULL THEN t.end_request_id
                             ELSE t.start_request_id END,
       closed_at = CASE WHEN s.first_cut_id IS NULL THEN t.closed_at
                        WHEN t.closed_at < t.created_at THEN s.cut_at
                        ELSE greatest(s.cut_at, t.created_at) END,
       outcome_evidence_request_id = coalesce(s.first_cut_id, t.outcome_evidence_request_id)
  FROM settled s
 WHERE t.id = s.turn_id
