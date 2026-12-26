WITH page AS MATERIALIZED (
    SELECT r.id
      FROM decisions.records r
     WHERE r.id > $1 AND r.created_at >= $2 AND ($3::text IS NULL OR r.point = $3)
     ORDER BY r.id
     LIMIT $4
), readable AS MATERIALIZED (
    SELECT may.id FROM decisions.replay_may_count_records(ARRAY(SELECT p.id FROM page p)) AS may (id)
     WHERE NOT $7
        OR may.id IN (SELECT known.id FROM decisions.knows_whose_text(ARRAY(SELECT p.id FROM page p)) AS known (id))
)
SELECT p.id,
       CASE WHEN m.id IS NOT NULL THEN
           jsonb_build_object('format', $5::text)
           || to_jsonb(r)
           || CASE WHEN $7 THEN '{}'::jsonb ELSE jsonb_build_object(
                  'state', '{}'::jsonb, 'request_body', '{}'::jsonb,
                  'response_raw', NULL, 'facts', NULL, 'error', NULL,
                  'questions', asked.types,
                  'composed', CASE WHEN r.composed IS NOT NULL THEN jsonb_build_object(
                      'verdict', jsonb_build_object('score', r.composed -> 'verdict' -> 'score')) END) END
           || jsonb_build_object('outcomes', coalesce(o.outcomes, '[]'::jsonb))
       END AS line
  FROM page p
  JOIN decisions.records r ON r.id = p.id
  LEFT JOIN readable m ON m.id = p.id
 CROSS JOIN LATERAL (
       SELECT coalesce(jsonb_object_agg(q.key, jsonb_build_object('type', q.value -> 'type')), '{}') AS types
         FROM jsonb_each(CASE jsonb_typeof(r.questions) WHEN 'object' THEN r.questions END) q) asked
 CROSS JOIN LATERAL (
       SELECT jsonb_agg(jsonb_build_object('label', x.label, 'label_source', x.label_source,
                                           'writer', x.writer,
                                           'evidence', CASE WHEN $7 THEN x.evidence END,
                                           'labelled_at', x.labelled_at)
                        ORDER BY x.labelled_at) AS outcomes
         FROM decisions.outcomes x
        WHERE x.record_id = r.id AND $6) o
 ORDER BY p.id
