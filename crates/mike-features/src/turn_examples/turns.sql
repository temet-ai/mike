WITH RECURSIVE looked_at AS MATERIALIZED (
    SELECT t.id
      FROM memory.operator_turns t
     WHERE t.closed_at >= $1 AND t.id > $2
     UNION
    SELECT o.operator_turn_id
      FROM decisions.opportunities o
     WHERE o.point IN ('turn_judge', 'correction_classifier')
       AND o.first_asked_at >= $1
       AND o.origin = 'live' AND o.eligibility = 'eligible'
       AND o.operator_turn_id > $2
     ORDER BY id
     LIMIT $3
), standing AS MATERIALIZED (
    SELECT t.id, t.session_id
      FROM looked_at l
      JOIN memory.operator_turns t ON t.id = l.id
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      JOIN sessions.sessions s ON s.id = t.session_id
      JOIN requests.requests r ON r.id = t.start_request_id
     WHERE t.closed_at IS NOT NULL
       AND t.final_assistant_text <> ''
       AND f.next_state IN ('resolved', 'none_session_settled')
       AND f.prompt_kind IN ('genuine', 'launcher')
       AND s.kind IN ('interactive', 'stage', 'unknown')
       AND r.claude_code_agent_id IS NULL
       AND NOT EXISTS (
             SELECT 1
               FROM eval.population_exclusions x
              WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL
                AND (x.operator_turn_id IS NULL OR x.operator_turn_id = t.id))
), line AS (
    SELECT g.session_id AS of_session, s.id, s.parent_session_id, 0 AS depth
      FROM (SELECT DISTINCT session_id FROM standing) g
      JOIN sessions.sessions s ON s.id = g.session_id
     UNION ALL
    SELECT line.of_session, p.id, p.parent_session_id, line.depth + 1
      FROM line
      JOIN sessions.sessions p ON p.id = line.parent_session_id
     WHERE line.depth < 50
), family AS (
    SELECT DISTINCT ON (of_session) of_session, 'session:' || id AS group_key
      FROM line
     ORDER BY of_session, depth DESC
)
SELECT l.id, f.group_key
  FROM looked_at l
  LEFT JOIN standing t ON t.id = l.id
  LEFT JOIN family f ON f.of_session = t.session_id
 ORDER BY l.id
