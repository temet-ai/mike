WITH places AS (
    SELECT coalesce(a.read_judged_at, now() - interval '90 days') AS source_at,
           coalesce(a.read_item_id, 0) AS source_item,
           b.read_judged_at AS target_at, b.read_item_id AS target_item
      FROM state.project_work b
      LEFT JOIN state.project_work a ON a.id = $2
     WHERE b.id = $3
), own AS (
    DELETE FROM state.project_review_exceptions e
     WHERE e.project_work_id = $2
    RETURNING e.supplied_item_id, e.judged_at, e.unread
), since AS (
    SELECT least(p.source_at, p.target_at, (SELECT min(judged_at) FROM own)) AS at FROM places p
), verdicts AS (
    SELECT v.supplied_item_id, v.available_at AS judged_at,
           coalesce(o.unread, (v.available_at, v.supplied_item_id) > (p.source_at, p.source_item)) AS unread,
           (v.available_at, v.supplied_item_id) > (p.target_at, p.target_item) AS ahead
      FROM places p
     CROSS JOIN decisions.independent_supply_verdicts v
      JOIN memory.supplied_items i ON i.id = v.supplied_item_id AND i.lesson_id IS NOT NULL
      JOIN sessions.sessions s ON s.id = i.session_id AND s.project_id = $1
      LEFT JOIN own o ON o.supplied_item_id = v.supplied_item_id AND o.judged_at = v.available_at
     WHERE v.available_at >= (SELECT at FROM since)
)
INSERT INTO state.project_review_exceptions (project_work_id, supplied_item_id, judged_at, unread)
SELECT $3, supplied_item_id, judged_at, unread
  FROM verdicts
 WHERE unread <> ahead
    ON CONFLICT (project_work_id, supplied_item_id) DO UPDATE
   SET judged_at = EXCLUDED.judged_at, unread = EXCLUDED.unread
