WITH filed AS MATERIALIZED (
    SELECT DISTINCT ON (l.id)
           l.id, l.project_id, l.session_id, l.created_at, btrim(e.value) AS topic
      FROM decisions.evidence e
      JOIN memory.lessons l ON l.id = (e.detail ->> 'lesson_id')::bigint
      JOIN sessions.sessions s ON s.id = l.session_id AND s.launcher IS DISTINCT FROM 'mike_job'
     WHERE e.point = 'topic_assign' AND e.source IN ('authored_topic', 'tagged_topic')
       AND e.state = 'settled' AND NOT e.withdrawn
       AND NOT EXISTS (SELECT 1 FROM decisions.evidence later WHERE later.supersedes_id = e.id)
       AND l.project_id IS NOT NULL AND l.created_at >= $1
       AND btrim(e.value) !~ '^(shared|verifier|technique):'
     ORDER BY l.id, e.source, e.id DESC
),
replaced AS MATERIALIZED (
    SELECT DISTINCT n.id AS newer, o.id AS older, n.project_id, n.session_id, n.created_at,
           btrim(o.topic) AS from_topic, btrim(n.topic) AS to_topic
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
      JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'declared'
      JOIN memory.lessons n ON n.id = r.from_lesson_id
      JOIN memory.lessons o ON o.id = r.to_lesson_id AND o.project_id = n.project_id
     WHERE btrim(n.topic) <> btrim(o.topic)
       AND NOT r.evidence_json ? 'inherited_from_lesson'
       AND btrim(n.topic) !~ '^(shared|verifier|technique):'
       AND btrim(o.topic) !~ '^(shared|verifier|technique):'
),
taken_over AS (
    SELECT DISTINCT ON (x.project_id, x.from_topic)
           x.project_id, x.from_topic AS one_topic, x.to_topic AS other_topic,
           x.older AS one, x.newer AS other, x.session_id,
           min(x.created_at) OVER topic AS first_at, x.created_at AS at
      FROM replaced x
     WHERE NOT EXISTS (SELECT 1 FROM replaced y
                        WHERE (y.project_id, y.from_topic) = (x.project_id, x.from_topic)
                          AND y.to_topic <> x.to_topic)
       AND NOT EXISTS (SELECT 1 FROM memory.lessons l
                        WHERE l.project_id = x.project_id AND btrim(l.topic) = x.from_topic
                          AND l.archived_at IS NULL)
    WINDOW topic AS (PARTITION BY x.project_id, x.from_topic)
     ORDER BY x.project_id, x.from_topic, x.created_at DESC, x.newer DESC, x.older DESC
),
apart AS (
    SELECT DISTINCT ON (a.project_id, a.topic, b.topic)
           a.project_id, a.topic AS one_topic, b.topic AS other_topic,
           a.id AS one, b.id AS other, a.session_id,
           least(a.created_at, b.created_at) AS first_at,
           greatest(a.created_at, b.created_at) AS at
      FROM filed a
      JOIN filed b ON b.session_id = a.session_id AND b.project_id = a.project_id
                  AND a.topic COLLATE "C" < b.topic COLLATE "C"
     WHERE NOT EXISTS (SELECT 1 FROM replaced x
                        WHERE x.project_id = a.project_id
                          AND ((x.from_topic = a.topic AND x.to_topic = b.topic)
                            OR (x.from_topic = b.topic AND x.to_topic = a.topic)))
     ORDER BY a.project_id, a.topic, b.topic, greatest(a.created_at, b.created_at), a.id, b.id
),
pairs AS MATERIALIZED (
    SELECT row_number() OVER () AS n, p.*
      FROM (SELECT 'filed_apart' AS source, false AS same, a.* FROM apart a
            UNION ALL
            SELECT 'topic_taken_over', true, t.* FROM taken_over t WHERE t.at >= $1) p
),
moves AS MATERIALIZED (
    SELECT c.lesson_id, c.old_value, c.changed_at,
           lag(c.changed_at) OVER (PARTITION BY c.lesson_id ORDER BY c.id) AS before_that
      FROM memory.lesson_changes c
     WHERE c.field = 'topic'
),
spans AS MATERIALIZED (
    SELECT l.id, l.project_id, btrim(l.topic) AS topic,
           coalesce(last.at, l.created_at) AS since, 'infinity'::timestamptz AS until
      FROM memory.lessons l
      LEFT JOIN (SELECT lesson_id, max(changed_at) AS at FROM moves GROUP BY lesson_id) last
             ON last.lesson_id = l.id
     WHERE l.topic IS NOT NULL AND l.project_id IN (SELECT project_id FROM pairs)
    UNION ALL
    SELECT l.id, l.project_id, btrim(m.old_value), coalesce(m.before_that, l.created_at), m.changed_at
      FROM moves m
      JOIN memory.lessons l ON l.id = m.lesson_id
     WHERE m.old_value IS NOT NULL AND l.project_id IN (SELECT project_id FROM pairs)
),
held AS MATERIALIZED (
    SELECT p.n, p.at, t.side, l.id, l.text, l.embedding, l.embedding_model,
           row_number() OVER (PARTITION BY p.n, t.side ORDER BY l.created_at DESC, l.id DESC) AS newest
      FROM pairs p
     CROSS JOIN LATERAL (VALUES (1, p.one_topic), (2, p.other_topic)) AS t (side, topic)
      JOIN spans s ON s.project_id = p.project_id AND s.topic = t.topic
                  AND s.since <= p.at AND s.until > p.at
      JOIN memory.lessons l ON l.id = s.id
                           AND (l.archived_at IS NULL OR l.archived_at >= p.first_at)
),
sides AS (
    SELECT h.n, h.side, count(*) AS lessons,
           jsonb_agg(jsonb_build_object('id', h.id, 'text', coalesce(reworded.old_value, h.text))
                     ORDER BY h.newest) FILTER (WHERE h.newest <= $2) AS samples
      FROM held h
      LEFT JOIN LATERAL (
            SELECT c.old_value FROM memory.lesson_changes c
             WHERE h.newest <= $2 AND c.lesson_id = h.id AND c.field = 'text' AND c.changed_at > h.at
             ORDER BY c.id LIMIT 1) reworded ON true
     GROUP BY h.n, h.side
),
centres AS (
    SELECT n, side, embedding_model, avg(embedding) AS centre
      FROM held WHERE embedding IS NOT NULL
     GROUP BY n, side, embedding_model
),
near AS (
    SELECT a.n, min(a.centre <=> b.centre)::float8 AS distance
      FROM centres a
      JOIN centres b ON b.n = a.n AND b.embedding_model = a.embedding_model AND b.side = 2
     WHERE a.side = 1
     GROUP BY a.n
),
read AS (
    SELECT o.n, jsonb_agg(decisions.learning_origin('lesson', o.lesson_id::text) ORDER BY o.lesson_id) AS origins
      FROM (SELECT n, one AS lesson_id FROM pairs
            UNION SELECT n, other FROM pairs
            UNION SELECT n, id FROM held WHERE newest <= $2) o
     GROUP BY o.n
),
groups AS (
    SELECT g.session_id, decisions.learning_group(g.session_id) AS group_key
      FROM (SELECT DISTINCT session_id FROM pairs WHERE session_id IS NOT NULL) g
)
SELECT p.source, p.same, p.project_id, p.one_topic, p.other_topic, p.one, p.other, p.session_id, p.at,
       coalesce(g.group_key, 'lesson_family:' || p.one) AS group_key,
       a.lessons AS one_lessons, b.lessons AS other_lessons,
       a.samples AS one_samples, b.samples AS other_samples,
       EXISTS (SELECT 1 FROM memory.skill_drafts d
                WHERE d.project_id = p.project_id AND d.topic = p.one_topic
                  AND d.status = 'accepted' AND d.created_at <= p.at) AS one_shipped,
       EXISTS (SELECT 1 FROM memory.skill_drafts d
                WHERE d.project_id = p.project_id AND d.topic = p.other_topic
                  AND d.status = 'accepted' AND d.created_at <= p.at) AS other_shipped,
       near.distance, read.origins
  FROM pairs p
  JOIN sides a ON a.n = p.n AND a.side = 1
  JOIN sides b ON b.n = p.n AND b.side = 2
  JOIN read ON read.n = p.n
  LEFT JOIN near ON near.n = p.n
  LEFT JOIN groups g ON g.session_id = p.session_id
 ORDER BY p.at, p.one, p.other
