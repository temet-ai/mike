WITH waiting AS (
    SELECT DISTINCT e.consumer, e.destination, e.attempt_id, e.decided_at
      FROM decisions.effects e
     WHERE e.status = 'intended' AND e.destination <> '' AND e.decided_at >= $1
       AND e.consumer = ANY(ARRAY['lesson_topic', 'lesson_audience', 'lesson_placement',
               'lesson_shape_findings', 'topic_merges', 'lesson_relations', 'lesson_write',
               'proposal_list', 'recall_topics'])
),
changed AS (
    SELECT w.consumer, w.destination, 'lesson_change:' || c.id AS receipt, c.changed_at AS at
      FROM waiting w
      JOIN memory.lesson_changes c ON c.attempt_id = w.attempt_id
       AND c.field = CASE w.consumer WHEN 'lesson_topic' THEN 'topic'
                                     WHEN 'lesson_audience' THEN 'audience'
                                     WHEN 'lesson_placement' THEN 'placement' END
       AND w.destination = 'lesson:' || c.lesson_id
),
found AS (
    SELECT w.consumer, w.destination, 'lesson_shape_finding:' || f.lesson_id AS receipt, f.found_at AS at
      FROM waiting w
      JOIN memory.lesson_shape_findings f ON w.destination = 'lesson:' || f.lesson_id
     WHERE w.consumer = 'lesson_shape_findings' AND f.found_at >= w.decided_at
),
merged AS (
    SELECT w.consumer, w.destination, 'topic_merge:' || m.id AS receipt, m.created_at AS at
      FROM waiting w
      JOIN memory.topic_merges m ON m.attempt_id = w.attempt_id
     WHERE w.consumer = 'topic_merges'
       AND w.destination = 'topics:' || m.project_id || '/' || least(m.from_topic COLLATE "C", m.to_topic COLLATE "C")
                           || '|' || greatest(m.from_topic COLLATE "C", m.to_topic COLLATE "C")
),
related AS (
    SELECT w.consumer, w.destination, 'lesson_relation:' || r.id AS receipt, r.created_at AS at
      FROM waiting w
      JOIN memory.lesson_relations r
        ON r.created_at >= $1 AND r.evidence_json ->> 'decision_attempt_id' = w.attempt_id::text
     WHERE w.consumer = 'lesson_relations'
        OR (w.consumer = 'lesson_write' AND w.destination LIKE '%/lesson:' || r.to_lesson_id)
),
stored AS (
    SELECT w.consumer, w.destination, 'lesson_proposal_evidence:' || p.id AS receipt, p.created_at AS at
      FROM waiting w
      JOIN memory.lesson_proposal_evidence p
        ON p.created_at >= $1
       AND w.destination = CASE WHEN p.verdict_id IS NOT NULL THEN 'proposal:verdict:' || p.verdict_id
                                WHEN p.interjection_id IS NOT NULL THEN 'proposal:interjection:' || p.interjection_id
                                ELSE 'proposal:finish_check:' || p.finish_check_turn_id END
     WHERE w.consumer = 'lesson_placement'
),
shown AS (
    SELECT w.consumer, w.destination, 'proposal_impression:' || min(i.id) AS receipt, min(i.shown_at) AS at
      FROM waiting w
      JOIN memory.proposal_impressions i
        ON w.destination = 'review:' || i.subject AND i.shown_at >= w.decided_at
     WHERE w.consumer = 'proposal_list'
     GROUP BY w.consumer, w.destination
),
mapped AS (
    SELECT w.consumer, w.destination, 'recall_topic:' || t.project_id || '/' || t.topic AS receipt, t.seen_at AS at
      FROM waiting w
      JOIN memory.recall_topics t
        ON w.destination = 'recall:' || t.project_id || '/' || t.topic AND t.seen_at >= w.decided_at
     WHERE w.consumer = 'recall_topics'
)
SELECT consumer, destination, min(receipt) AS receipt, min(at) AS at
  FROM (SELECT * FROM changed UNION ALL SELECT * FROM found UNION ALL SELECT * FROM merged
        UNION ALL SELECT * FROM related UNION ALL SELECT * FROM stored UNION ALL SELECT * FROM shown
        UNION ALL SELECT * FROM mapped) a
 GROUP BY consumer, destination
