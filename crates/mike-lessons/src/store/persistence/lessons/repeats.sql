-- Two lessons in use that state the same rule: the older one, and the newer one that is sent in its place.
SELECT pair.older AS "older!", pair.newer AS "newer!"
  FROM memory.lesson_relations r
  JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code IN ('refines', 'recurs')
  JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code <> 'contested'
  JOIN memory.lessons a ON a.id = r.from_lesson_id
  JOIN memory.lessons b ON b.id = r.to_lesson_id
 CROSS JOIN LATERAL (
       SELECT CASE WHEN (a.created_at, a.id) < (b.created_at, b.id) THEN a.id ELSE b.id END AS older,
              CASE WHEN (a.created_at, a.id) < (b.created_at, b.id) THEN b.id ELSE a.id END AS newer
       ) pair
 WHERE (r.evidence_json ->> 'jev_probability')::float8 >= $1
   AND a.archived_at IS NULL AND a.retired_at IS NULL
   AND b.archived_at IS NULL AND b.retired_at IS NULL
   AND ($2::bigint[] IS NULL OR a.id = ANY($2) OR b.id = ANY($2))
