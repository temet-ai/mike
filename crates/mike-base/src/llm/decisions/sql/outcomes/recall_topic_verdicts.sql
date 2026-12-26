-- Only what the very request carried that the topic was looked up for. A lookup whose request is not
-- known gets no label.
WITH mapped AS (
    SELECT r.id AS record_id, asked_for.request_id, r.project_id, t.topic
      FROM decisions.records r
      JOIN decisions.attempts a ON a.record_id = r.id
      JOIN decisions.attempt_requests asked_for ON asked_for.attempt_id = a.id
      CROSS JOIN LATERAL jsonb_array_elements_text(
               COALESCE(r.composed -> 'verdict' -> 'mapped_topics', '[]'::jsonb)
           ) t(topic)
     WHERE r.point = 'recall_topic'
       AND r.created_at >= now() - interval '30 days'
       AND r.applied = 'chosen'
       AND r.project_id IS NOT NULL
),
supplied AS (
    SELECT m.record_id, si.id AS supplied_item_id
      FROM mapped m
      JOIN memory.lessons ls ON ls.project_id = m.project_id AND ls.topic = m.topic
      JOIN memory.supplied_items si
        ON si.request_id = m.request_id
       AND si.item_kind = 'lesson'
       AND si.lesson_id = ls.id
),
verdicts AS (
    SELECT s.record_id,
           bool_or(COALESCE(v.hand_verdict, v.verdict) = 'used') AS useful,
           count(DISTINCT s.supplied_item_id) AS items,
           decisions.one_writer(array_agg(DISTINCT decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL))) AS writer
      FROM supplied s
      JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = s.supplied_item_id
     GROUP BY s.record_id
)
INSERT INTO decisions.outcomes (record_id, label, label_source, evidence, writer)
SELECT v.record_id,
       CASE WHEN v.useful THEN 'right' ELSE 'wrong' END,
       'recalled_lesson_verdict',
       jsonb_build_object('judged_items', v.items, 'any_used', v.useful),
       v.writer
  FROM verdicts v
 WHERE NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                    WHERE o.record_id = v.record_id AND o.label_source = 'recalled_lesson_verdict')
ON CONFLICT (record_id, label_source, label) DO NOTHING
