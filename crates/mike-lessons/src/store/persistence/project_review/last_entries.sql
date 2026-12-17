SELECT DISTINCT ON ((e.entry ->> 'id')::bigint) e.entry
  FROM state.actor_checkpoints c
 CROSS JOIN LATERAL jsonb_array_elements(c.body -> 'lessons') AS e(entry)
 WHERE c.project_work_id = $1 AND (e.entry ->> 'id')::bigint = ANY($2)
 ORDER BY (e.entry ->> 'id')::bigint, c.version DESC
