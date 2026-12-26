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
       v.evidence AS quote, v.disputes, v.of_current_text,
       r.item_id IS NOT NULL AS revised, count(*) OVER () AS waiting
  FROM state.project_verdicts_waiting q
  JOIN memory.lesson_verdicts v ON v.supplied_item_id = q.supplied_item_id
  LEFT JOIN read r ON r.item_id = q.supplied_item_id
 WHERE q.project_id = $1 AND q.judged_at >= (SELECT at FROM since)
 ORDER BY q.judged_at, q.supplied_item_id
 LIMIT $3
