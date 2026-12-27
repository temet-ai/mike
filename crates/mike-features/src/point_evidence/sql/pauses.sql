WITH active AS MATERIALIZED (
        SELECT DISTINCT t.session_id
          FROM memory.operator_turns t
         WHERE t.created_at >= $1
           AND NOT sessions.a_program_drives(t.session_id)
           AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                            WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL)
    ), stops AS (
        SELECT t.id, t.session_id, lead(t.id) OVER in_order AS next_id
          FROM active a
          JOIN memory.operator_turns t ON t.session_id = a.session_id
        WINDOW in_order AS (PARTITION BY t.session_id ORDER BY t.id)
    ), ended AS (
        SELECT s.session_id, r.completed_at + interval '1 minute' AS decided_at, n.id AS next_turn_id,
               n.created_at AS next_at, n.closed_at AS next_closed_at, coalesce(n.user_prompt, '') AS next_message,
               f.prompt_kind = 'genuine' AS by_the_operator
          FROM stops s
          JOIN memory.turn_facts e ON e.operator_turn_id = s.id
          JOIN requests.requests r ON r.id = e.stop_request_id
          JOIN memory.operator_turns n ON n.id = s.next_id
          JOIN memory.turn_facts f ON f.operator_turn_id = n.id
         WHERE r.completed_at + interval '1 minute' < n.created_at
           AND NOT eval.is_excluded(n.session_id, n.id)
           AND ((f.prompt_kind = 'genuine' AND n.opened_by = 'operator')
                OR (f.prompt_kind = 'task-notification'
                    AND n.opened_by = 'machine'
                    AND n.tool_call_count > 0
                    AND n.closed_at IS NOT NULL))
    ), numbered AS (
        SELECT e.*, row_number() OVER (PARTITION BY e.session_id, e.by_the_operator
                                       ORDER BY e.next_turn_id) AS nth
          FROM ended e
    )
SELECT n.session_id, n.decided_at, n.next_turn_id, n.next_at, n.next_closed_at, n.next_message,
       n.by_the_operator, decisions.learning_group(n.session_id) AS group_key
  FROM numbered n
 WHERE n.decided_at >= $1
   AND ((n.by_the_operator AND char_length(n.next_message) BETWEEN 1 AND 600)
        OR (NOT n.by_the_operator AND n.nth = 1 AND n.session_id % 8 = 0))
 ORDER BY n.next_turn_id
