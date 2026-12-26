WITH calls AS (
    SELECT u.id, u.input ->> 'topic' AS topic,
           coalesce(
               (regexp_match(r.content::text, 'Recorded lesson ([0-9]+)'))[1],
               (regexp_match(r.content::text, '\\"id\\":([0-9]+)'))[1])::bigint AS lesson_id
      FROM tools.uses u
      JOIN tools.results r ON r.tool_use_id = u.id AND NOT r.is_error
     WHERE u.tool_name IN ('mcp__tether__record_lesson', 'mcp__mike__record_lesson', 'record_lesson')
       AND u.created_at >= $1
),
filing AS (
    SELECT r.created_at, (e ->> 'id')::bigint AS lesson_id
      FROM decisions.records r
     CROSS JOIN LATERAL jsonb_array_elements(r.state -> 'lessons') e
     WHERE r.point = 'topic_assign' AND r.created_at >= $1
),
given AS (
    SELECT c.lesson_id, btrim(c.topic) AS topic, 'tool_use:' || c.id AS seen_in
      FROM calls c
     WHERE c.lesson_id IS NOT NULL
    UNION ALL
    SELECT l.id, btrim(l.topic), 'lesson_row'
      FROM memory.lessons l
      JOIN memory.lesson_sources src ON src.id = l.source_id AND src.code = 'operator'
     WHERE l.topic IS NOT NULL
       AND l.created_at >= (SELECT min(f.created_at) FROM filing f)
       AND NOT EXISTS (SELECT 1 FROM filing f WHERE f.lesson_id = l.id)
       AND NOT EXISTS (SELECT 1 FROM decisions.records r
                        WHERE r.point = 'topic_assign' AND r.outcome <> 'ok'
                          AND r.created_at BETWEEN l.created_at AND l.created_at + interval '1 day')
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_changes c
                        WHERE c.lesson_id = l.id AND c.field = 'topic')
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_relations x
                         JOIN memory.lesson_relation_methods m ON m.id = x.method_id AND m.code = 'rewritten'
                        WHERE x.from_lesson_id = l.id)
),
topics AS (
    SELECT DISTINCT ON (l.id)
           'topic_assign' AS point, 'lesson_*' AS axis,
           'lesson:' || l.id || '/rev:1' AS item_key, g.topic AS value,
           'authored_topic' AS source, 'lesson:' || l.id AS source_key, l.created_at AS at,
           jsonb_build_object('lesson_id', l.id, 'seen_in', g.seen_in) AS detail
      FROM given g
      JOIN memory.lessons l ON l.id = g.lesson_id
     WHERE g.topic <> ''
     ORDER BY l.id, g.seen_in DESC
),
tagged AS (
    SELECT 'topic_assign' AS point, 'lesson_*' AS axis,
           'lesson:' || l.id || '/rev:1' AS item_key,
           btrim(CASE WHEN moved.id IS NULL THEN l.topic ELSE moved.old_value END) AS value,
           'tagged_topic' AS source, 'lesson:' || l.id AS source_key, l.created_at AS at,
           jsonb_build_object('lesson_id', l.id, 'seen_in', 'memory_tag') AS detail
      FROM memory.lessons l
      JOIN memory.lesson_sources src ON src.id = l.source_id AND src.code = 'harvester'
      LEFT JOIN LATERAL (
            SELECT x.id, x.old_value FROM memory.lesson_changes x
             WHERE x.lesson_id = l.id AND x.field = 'topic' ORDER BY x.id LIMIT 1) moved ON true
     WHERE l.created_at >= $1
       AND l.session_id IS NOT NULL
       AND btrim(coalesce(CASE WHEN moved.id IS NULL THEN l.topic ELSE moved.old_value END, '')) <> ''
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_relations x
                         JOIN memory.lesson_relation_methods m ON m.id = x.method_id AND m.code = 'rewritten'
                        WHERE x.from_lesson_id = l.id)
),
replacements AS (
    SELECT 'lesson_relation' AS point, 'relation' AS axis,
           'pair:' || r.from_lesson_id || '/' || r.to_lesson_id AS item_key,
           'supersedes' AS value, 'declared_replacement' AS source,
           'lesson:' || r.from_lesson_id || '/' || r.to_lesson_id AS source_key,
           n.created_at AS at,
           jsonb_build_object('newer', r.from_lesson_id, 'older', r.to_lesson_id,
                              'relation_id', r.id) AS detail
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
      JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'declared'
      JOIN memory.lessons n ON n.id = r.from_lesson_id
     WHERE r.created_at >= $1
       AND NOT r.evidence_json ? 'inherited_from_lesson'
),
found AS (
    SELECT * FROM topics
    UNION ALL
    SELECT * FROM tagged
    UNION ALL
    SELECT * FROM replacements
)
SELECT decisions.observe(coalesce(jsonb_agg(jsonb_build_object(
           'point', f.point, 'axis', f.axis, 'item_key', f.item_key, 'state', 'settled',
           'value', f.value, 'writer', 'session', 'source', f.source, 'source_version', 1,
           'source_key', f.source_key, 'observed_at', f.at, 'available_at', f.at,
           'detail', f.detail)), '[]'::jsonb))
  FROM found f
 WHERE NOT EXISTS (SELECT 1 FROM decisions.evidence e
                    WHERE e.point = f.point AND e.axis = f.axis AND e.item_key = f.item_key
                      AND e.source = f.source)
