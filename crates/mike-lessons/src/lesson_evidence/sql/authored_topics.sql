WITH cases AS (
    SELECT DISTINCT ON (e.item_key)
           l.id, l.revision, l.project_id, l.text, l.embedding, l.embedding_model, l.created_at,
           l.session_id, e.value AS topic, e.writer, e.source, e.source_version, e.source_key,
           e.item_key, e.available_at
      FROM decisions.evidence e
      JOIN memory.lessons l ON l.id = (e.detail ->> 'lesson_id')::bigint
     WHERE e.point = 'topic_assign' AND e.source = $2
       AND e.state = 'settled' AND NOT e.withdrawn
       AND l.project_id IS NOT NULL AND l.embedding IS NOT NULL AND l.created_at >= $1
     ORDER BY e.item_key, e.observation DESC
),
joined_later AS (
    SELECT r.project_id, r.created_at,
           ARRAY(SELECT c ->> 'topic' FROM jsonb_array_elements(r.state -> 'candidates') c) AS survivors
      FROM decisions.records r
     WHERE r.point = 'topic_merge' AND r.applied = 'chosen' AND r.created_at >= $1
),
filed AS (
    SELECT (e ->> 'id')::bigint AS lesson_id, min(r.created_at) AS at
      FROM decisions.records r
     CROSS JOIN LATERAL jsonb_array_elements(r.state -> 'lessons') e
     WHERE r.point = 'topic_assign' AND r.created_at >= $1
     GROUP BY 1
),
near AS (
    SELECT c.id AS lesson_id, (o.session_id IS NOT NULL AND o.session_id IS NOT DISTINCT FROM c.session_id) AS own,
           (c.embedding <=> o.embedding)::float8 AS distance,
           CASE WHEN moved.id IS NULL THEN o.topic ELSE moved.old_value END AS topic,
           o.id AS near_id, left(regexp_replace(btrim(o.text), '\s+', ' ', 'g'), 100) AS example
      FROM cases c
      JOIN memory.lessons o
        ON o.project_id = c.project_id AND o.id <> c.id AND o.embedding_model = c.embedding_model
       AND o.embedding IS NOT NULL AND o.created_at < c.created_at
       AND (o.archived_at IS NULL OR o.archived_at > c.created_at)
      JOIN memory.lesson_sources src ON src.id = o.source_id
      LEFT JOIN filed f ON f.lesson_id = o.id
      LEFT JOIN LATERAL (
            SELECT x.id, x.old_value FROM memory.lesson_changes x
             WHERE x.lesson_id = o.id AND x.field = 'topic' AND x.changed_at > c.created_at
             ORDER BY x.id LIMIT 1) moved ON true
     WHERE coalesce(f.at, CASE WHEN src.code = 'judge' THEN o.created_at + interval '1 day'
                               ELSE o.created_at END) < c.created_at
),
offered AS (
    SELECT n.lesson_id, n.topic, min(n.distance) AS distance, count(*) AS lessons,
           (array_agg(n.example ORDER BY n.distance, n.near_id))[1] AS example
      FROM near n
      JOIN cases c ON c.id = n.lesson_id
     WHERE n.topic IS NOT NULL AND NOT n.own
       AND n.topic NOT LIKE 'shared:%' AND n.topic NOT LIKE 'verifier:%'
       AND n.topic NOT LIKE 'technique:%'
       AND NOT EXISTS (SELECT 1 FROM joined_later j
                        WHERE j.project_id = c.project_id AND j.created_at > c.created_at
                          AND n.topic = ANY(j.survivors))
     GROUP BY n.lesson_id, n.topic
)
SELECT c.id, c.revision, c.project_id, c.text, c.created_at, c.session_id, c.topic, c.writer,
       c.source, c.source_version, c.source_key, c.item_key, c.available_at,
       CASE WHEN c.session_id IS NULL THEN 'lesson_family:' || c.id
            ELSE decisions.learning_group(c.session_id) END AS group_key,
       coalesce((SELECT jsonb_agg(jsonb_build_object('lesson_id', o.lesson_id, 'topic', o.topic,
                                      'distance', o.distance, 'lessons', o.lessons,
                                      'example', o.example)
                                  ORDER BY o.distance, o.topic)
                   FROM offered o WHERE o.lesson_id = c.id), '[]'::jsonb) AS near
  FROM cases c
 WHERE NOT EXISTS (SELECT 1 FROM joined_later j
                    WHERE j.project_id = c.project_id AND j.created_at > c.created_at
                      AND c.topic = ANY(j.survivors))
   AND NOT (EXISTS (SELECT 1 FROM near n WHERE n.lesson_id = c.id AND n.own AND n.topic = c.topic)
            AND NOT EXISTS (SELECT 1 FROM offered o WHERE o.lesson_id = c.id AND o.topic = c.topic))
 ORDER BY c.id
