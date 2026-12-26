WITH proven AS MATERIALIZED (
    SELECT DISTINCT g.turn_id FROM eval.turn_labels_in_force_v g WHERE g.is_proven
), due AS (
SELECT t.id
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  JOIN sessions.sessions ks ON ks.id = f.session_id
  JOIN requests.requests r ON r.id = t.start_request_id
  LEFT JOIN LATERAL (
      -- One indexed verdict PK lookup avoids scanning all verdict history; measured within periodic budget.
      SELECT v.bundle_id, v.next_genuine_request_id, v.reaction
        FROM memory.turn_verdicts v WHERE v.id = t.live_verdict_id OFFSET 0
  ) v ON true
  LEFT JOIN memory.reply_links_v k ON k.message_id = v.next_genuine_request_id
 WHERE t.closed_at >= now() - make_interval(days => $2)
   AND (t.outcome_source IS NULL OR t.outcome_source IN ('judge', 'frustration_close'))
   AND (
       (t.outcome_source IS NULL AND
           (f.prompt_kind <> 'genuine' OR sessions.session_class_of(ks.kind) = 'synthetic'
            OR r.claude_code_agent_id IS NOT NULL OR t.judge_failure_reason IN ('permanent', 'nothing_to_judge')))
       OR (t.outcome_source IN ('judge', 'frustration_close') AND
           (f.prompt_kind <> 'genuine' OR sessions.session_class_of(ks.kind) = 'synthetic'
            OR r.claude_code_agent_id IS NOT NULL
            OR f.next_state NOT IN ('resolved', 'none_session_settled')
            OR (t.outcome_source = 'frustration_close' AND f.next_state <> 'none_session_settled')
            OR t.reaction IS DISTINCT FROM
               CASE WHEN k.is_open AND v.reaction <> 'no_response' THEN 'unclear' ELSE v.reaction END
            OR (v.bundle_id = $1 AND v.next_genuine_request_id
                IS DISTINCT FROM f.next_genuine_request_id
                AND NOT (v.reaction = 'corrected'
                         AND memory.still_answers(v.next_genuine_request_id, t.id)))))
   )
UNION
SELECT t.id
  FROM memory.operator_turns t
  LEFT JOIN proven p ON p.turn_id = t.id
 WHERE t.closed_at >= now() - make_interval(days => $2)
   AND (p.turn_id IS NOT NULL) <> (t.outcome_source IS NOT DISTINCT FROM 'operator')
)
SELECT due.id AS "id!"
  FROM due
 ORDER BY due.id
 LIMIT $3
