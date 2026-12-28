-- Every live decision of one question as mike's own comparison counts them, with the inputs mike recorded.
-- The answers stay in the process that asks. No command prints a row of this query.
SELECT to_jsonb(row) FROM (
    SELECT p.item_id, p.item_key, p.yes_no, p.group_keys, p.example_id IS NOT NULL AS measured,
           p.answer, p.effective, p.status, said.surely,
           s.project_id AS project, coalesce(s.project_id = mine.project_id, false) AS in_your_project,
           CASE WHEN n.text_withdrawn_at IS NULL THEN n.features -> i.question_key END AS features
      FROM (:population) p
      JOIN decisions.items i ON i.id = p.item_id
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      LEFT JOIN decisions.snapshots n ON n.opportunity_id = o.id
      LEFT JOIN requests.requests q ON q.id = coalesce(i.request_id, o.request_id)
      LEFT JOIN memory.operator_turns t ON t.id = coalesce(i.operator_turn_id, o.operator_turn_id)
      LEFT JOIN sessions.sessions s ON s.id = coalesce(i.session_id, o.session_id, t.session_id, q.session_id)
      LEFT JOIN sessions.sessions mine ON mine.session_uuid = $(author)::uuid
       AND mine.project_id <> projects.sentinel_id()
      LEFT JOIN LATERAL (
            SELECT min(w.probability) AS surely
              FROM decisions.attempt_answers w JOIN decisions.attempts a ON a.id = w.attempt_id
             WHERE w.item_id = p.item_id AND w.decides AND a.role = 'active') said ON true
     ORDER BY p.item_id) row;
