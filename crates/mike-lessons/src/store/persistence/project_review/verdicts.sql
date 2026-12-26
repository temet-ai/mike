WITH since AS (
    SELECT least(w.read_judged_at,
                 (SELECT min(e.judged_at) FROM state.project_review_exceptions e
                   WHERE e.project_work_id = w.id AND e.unread)) AS at
      FROM state.project_work w WHERE w.id = $2
), read AS (
    SELECT DISTINCT unnest(c.read_calls) AS item_id
      FROM state.actor_checkpoints c
      JOIN state.project_work w ON w.id = c.project_work_id
      JOIN projects.projects p ON p.id = w.project_id
     WHERE (p.id = $1 OR p.merged_into_id = $1) AND c.created_at > now() - interval '30 days'
)
SELECT q.supplied_item_id AS item_id, q.judged_at, q.lesson_id, q.verdict AS label, q.rationale,
       CASE WHEN q.verdict = 'came_back' AND reply.session_id = i.session_id
                   AND NOT eval.is_excluded(reply.session_id, reply.operator_turn_id)
            THEN left(coalesce(reply.human_prompt, ''), 200) ELSE '' END AS quote,
       q.verdict = 'came_back' AS disputes,
       regexp_replace(btrim(i.item_text), '\s+', ' ', 'g') = regexp_replace(btrim(l.text), '\s+', ' ', 'g')
           AS of_current_text,
       r.item_id IS NOT NULL AS revised, count(*) OVER () AS waiting
  FROM state.project_verdicts_waiting q
  JOIN memory.supplied_items i ON i.id = q.supplied_item_id
  JOIN memory.lessons l ON l.id = q.lesson_id
  LEFT JOIN requests.requests origin ON origin.id = i.request_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = origin.operator_turn_id
  LEFT JOIN requests.requests reply ON reply.id = f.next_genuine_request_id
  LEFT JOIN read r ON r.item_id = q.supplied_item_id
 WHERE q.project_id = $1 AND q.judged_at >= (SELECT at FROM since)
 ORDER BY q.judged_at, q.supplied_item_id
 LIMIT $3
