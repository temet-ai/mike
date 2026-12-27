WITH active AS MATERIALIZED (
        SELECT s.id AS session_id
          FROM (SELECT DISTINCT session_id FROM memory.operator_turns WHERE created_at >= $1) t
          JOIN sessions.sessions s ON s.id = t.session_id
         WHERE NOT sessions.is_driven_by_a_program(s.launcher, s.cwd)
           AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                            WHERE x.session_id = s.id AND x.withdrawn_at IS NULL)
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
           AND ((f.prompt_kind = 'genuine' AND n.opened_by = 'operator')
                OR (f.prompt_kind = 'task-notification'
                    AND n.opened_by = 'machine'
                    AND n.tool_call_count > 0
                    AND n.closed_at IS NOT NULL))
    ), numbered AS (
        SELECT e.*, row_number() OVER (PARTITION BY e.session_id, e.by_the_operator
                                       ORDER BY e.next_turn_id) AS nth
          FROM ended e
    ), kept AS MATERIALIZED (
        SELECT * FROM numbered n
         WHERE n.decided_at >= $1
           AND ((n.by_the_operator AND char_length(n.next_message) BETWEEN 1 AND 600)
                OR (NOT n.by_the_operator AND n.nth = 1 AND n.session_id % 8 = 0))
    ), families AS MATERIALIZED (
        SELECT k.session_id, decisions.learning_group(k.session_id) AS group_key
          FROM (SELECT DISTINCT session_id FROM kept) k
    )
SELECT n.session_id, n.decided_at, n.next_turn_id, n.next_at, n.next_closed_at, n.next_message,
       n.by_the_operator, f.group_key
  FROM kept n
  JOIN families f ON f.session_id = n.session_id
 ORDER BY n.next_turn_id
