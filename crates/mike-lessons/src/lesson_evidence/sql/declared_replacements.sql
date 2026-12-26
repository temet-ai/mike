WITH named AS (
    SELECT (e.detail ->> 'newer')::bigint AS newer, count(DISTINCT e.detail ->> 'older') AS olders
      FROM decisions.evidence e
     WHERE e.point = 'lesson_relation' AND e.source = 'declared_replacement'
       AND e.state = 'settled' AND NOT e.withdrawn
     GROUP BY 1
)
SELECT DISTINCT ON (e.item_key)
       n.id AS newer, n.created_at AS newer_at, n.text AS newer_text,
       o.id AS older, o.created_at AS older_at,
       CASE WHEN reworded.id IS NULL THEN o.text ELSE reworded.old_value END AS older_text,
       (n.embedding <=> o.embedding)::float8 AS distance, src.code AS older_source, named.olders,
       n.session_id, e.value AS target, e.writer, e.source, e.source_version, e.source_key,
       e.item_key, e.available_at,
       CASE WHEN n.session_id IS NULL THEN 'lesson_family:' || o.id
            ELSE decisions.learning_group(n.session_id) END AS group_key,
       jsonb_build_array(decisions.learning_origin('lesson', n.id::text),
                         decisions.learning_origin('lesson', o.id::text)) AS origins
  FROM decisions.evidence e
  JOIN memory.lessons n ON n.id = (e.detail ->> 'newer')::bigint
  JOIN memory.lessons o ON o.id = (e.detail ->> 'older')::bigint
  JOIN memory.lesson_sources src ON src.id = o.source_id
  JOIN named ON named.newer = n.id
  LEFT JOIN LATERAL (
        SELECT x.id, x.old_value FROM memory.lesson_changes x
         WHERE x.lesson_id = o.id AND x.field = 'text' AND x.changed_at > n.created_at
         ORDER BY x.id LIMIT 1) reworded ON true
 WHERE e.point = 'lesson_relation' AND e.source = 'declared_replacement'
   AND e.state = 'settled' AND NOT e.withdrawn
   AND n.created_at >= $1
   AND n.embedding IS NOT NULL AND o.embedding IS NOT NULL
   AND n.embedding_model = o.embedding_model
 ORDER BY e.item_key, e.observation DESC
