-- OFFSET 0 keeps the look-up of proof one per row: joined, the whole view is built for each page.
WITH page AS (
    SELECT r.id, r.created_at, r.mode, r.question_set,
           coalesce(r.served_model, r.model_requested) AS model, r.outcome, r.error, r.applied,
           r.latency_ms, r.session_id, r.operator_turn_id, r.request_id, r.machine_uuid, r.answers,
           p.is_right, p.writer, p.source
      FROM decisions.records r
      LEFT JOIN LATERAL (
           SELECT bool_and(e.incumbent = e.target) AS is_right, min(e.writer) AS writer,
                  min(e.source) AS source
             FROM decisions.attempts a
             JOIN decisions.opportunities o ON o.id = a.opportunity_id
             JOIN decisions.items i ON i.opportunity_id = o.id
             JOIN LATERAL (
                  SELECT x.incumbent, x.target, x.writer, x.source
                    FROM decisions.learning_evidence x
                   WHERE x.point = o.point AND x.variant = o.variant AND x.axis = i.axis
                     AND x.item_key = i.item_key AND x.incumbent IS NOT NULL
                  OFFSET 0) e ON true
            WHERE a.record_id = r.id) p ON true
     WHERE r.point = $1 AND r.created_at >= $2 AND r.mode IN ('on', 'shadow')
       AND ($3::bigint IS NULL OR (r.created_at, r.id) <
            (SELECT b.created_at, b.id FROM decisions.records b WHERE b.id = $3))
       AND CASE $4::text
           WHEN 'failed' THEN r.outcome <> 'ok'
           WHEN 'wrong' THEN coalesce(NOT p.is_right,
                EXISTS (SELECT 1 FROM decisions.labels l
                         WHERE l.record_id = r.id AND NOT l.is_right
                           AND l.writer NOT IN ('jev', 'our_model')))
           WHEN 'unlabelled' THEN r.outcome = 'ok' AND p.is_right IS NULL
                AND NOT EXISTS (SELECT 1 FROM decisions.labels l WHERE l.record_id = r.id)
           ELSE true END
     ORDER BY r.created_at DESC, r.id DESC
     LIMIT $5
),
labelled AS (
    SELECT DISTINCT ON (l.record_id) l.record_id, l.writer, l.label_source, l.is_right
      FROM decisions.labels l
     WHERE l.record_id IN (SELECT id FROM page)
     ORDER BY l.record_id, $4::text = 'wrong' AND l.is_right, l.writer_rank, l.labelled_at DESC,
              l.label_source
)
SELECT g.id, g.created_at AS at, g.mode, g.question_set, g.model, g.outcome,
       CASE WHEN g.error IS NOT NULL AND decisions.why_text_is_held(g.id) IS NULL THEN g.error END AS error, g.applied,
       g.latency_ms, g.answers, s.session_uuid, s.title AS session_title, g.operator_turn_id,
       g.request_id, m.name AS machine, g.is_right IS NOT NULL AS proven,
       coalesce(g.is_right, l.is_right) AS label_right, coalesce(g.writer, l.writer) AS label_writer,
       coalesce(g.source, l.label_source) AS label_source
  FROM page g
  LEFT JOIN labelled l ON l.record_id = g.id
  LEFT JOIN sessions.sessions s ON s.id = g.session_id
  LEFT JOIN projects.machines m ON m.machine_uuid = g.machine_uuid
 ORDER BY g.created_at DESC, g.id DESC
