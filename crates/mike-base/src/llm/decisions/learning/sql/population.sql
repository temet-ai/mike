WITH due AS MATERIALIZED (
    SELECT i.id AS item_id, i.item_key, i.target_type, i.options, i.opportunity_id, i.question_key,
           o.first_asked_at,
           coalesce(i.group_key, o.group_key) AS group_key,
           coalesce(i.session_id, o.session_id) AS session_id
      FROM decisions.opportunities o
      JOIN decisions.items i ON i.opportunity_id = o.id
     WHERE o.point = $1 AND o.variant = $2 AND i.axis = $3
       AND o.first_asked_at BETWEEN $4 AND $5
       AND o.origin = 'live' AND o.mode = 'on' AND o.eligibility = 'eligible'
       AND i.left_out_by IS NULL
), labels AS MATERIALIZED (
    SELECT e.id, e.item_key, e.session_id, e.group_key, e.writer, e.target,
           coalesce(e.ask, CASE WHEN e.ask_digest IS NOT NULL THEN $9::jsonb -> e.id::text END) AS ask,
           e.features, e.decided_at, e.known_at, e.source, e.source_version,
           decisions.learning_example_stands(e.id) AS stands
      FROM decisions.learning_evidence e
     WHERE e.point = $1 AND e.variant = $2 AND e.axis = $3
       AND e.item_key IN (SELECT item_key FROM due)
), agreed AS (
    SELECT item_key
      FROM labels
     GROUP BY item_key
    HAVING min(target) = max(target) AND max(known_at) <= $5
), sources AS (
    SELECT DISTINCT ON (source) source, version, writer, role, measured_outcome_version
      FROM decisions.learning_sources
     WHERE point = $1 AND axis IN ($3, '*')
     ORDER BY source, axis = '*'
), aligned AS MATERIALIZED (
    SELECT DISTINCT ON (d.item_id) d.item_id, l.id, l.group_key, l.session_id
      FROM due d
      JOIN agreed g ON g.item_key = d.item_key
      JOIN labels l ON l.item_key = g.item_key
      JOIN sources s ON s.source = l.source AND s.writer = l.writer AND s.role = 'fit'
                    AND s.version = l.source_version AND s.measured_outcome_version = l.source_version
      LEFT JOIN decisions.snapshots n ON n.opportunity_id = d.opportunity_id
      LEFT JOIN LATERAL (
          SELECT q.value ->> 'type' AS kind, q.value -> 'criteria' AS criteria
            FROM jsonb_each(CASE WHEN jsonb_typeof(l.ask -> 'questions') = 'object'
                                 THEN l.ask -> 'questions' END) q
           WHERE decisions.learning_axis(q.key) = $3
             AND (q.key = l.ask ->> 'question_key' OR
                  (NOT l.ask ? 'question_key' AND (l.ask -> 'questions') - q.key = '{}'))
      ) question ON true
      LEFT JOIN LATERAL (
          SELECT jsonb_agg(option) AS choices
            FROM jsonb_object_keys(CASE WHEN jsonb_typeof(question.criteria) = 'object'
                                        THEN question.criteria END) AS option
      ) stated ON d.target_type = 'choice'
      LEFT JOIN LATERAL (
          SELECT jsonb_agg(DISTINCT substring(feature FROM '^opt/(.+)/[^/]+$')) AS choices
            FROM jsonb_object_keys(l.features) feature
           WHERE feature ~ '^opt/.+/[^/]+$'
      ) ranked ON d.target_type = 'choice'
     WHERE (d.session_id IS NULL OR l.session_id IS NULL OR d.session_id = l.session_id)
       AND l.decided_at <= d.first_asked_at + interval '1 minute'
       AND l.stands
       AND (n.features -> d.question_key IS NULL OR n.features -> d.question_key = l.features)
       AND CASE d.target_type
             WHEN 'yes_no' THEN l.target IN ('true', 'false')
                            AND (l.ask IS NULL OR question.kind = 'noul')
             WHEN 'choice' THEN d.options ? l.target
                            AND (l.ask IS NULL OR question.kind = 'choice' AND stated.choices IS NOT NULL)
                            AND d.options @> coalesce(stated.choices, ranked.choices)
                            AND d.options <@ coalesce(stated.choices, ranked.choices)
                            AND (ranked.choices IS NULL OR
                                 d.options @> ranked.choices AND d.options <@ ranked.choices)
                            AND (question.criteria IS NULL OR n.questions -> d.question_key IS NULL
                                 OR n.questions -> d.question_key -> 'criteria' = question.criteria)
             WHEN 'score' THEN question.kind = 'score'
                            AND d.options = to_jsonb(jsonb_array_length(
                                   CASE WHEN jsonb_typeof(question.criteria) = 'array'
                                        THEN question.criteria END))
           END
       AND NOT EXISTS (
           SELECT 1
             FROM decisions.attempts a
             JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
            WHERE d.target_type = 'choice' AND question.criteria IS NOT NULL
              AND a.opportunity_id = d.opportunity_id AND a.role = 'active' AND a.asked_at <= $5
              AND r.questions ? d.question_key
              AND r.questions -> d.question_key -> 'criteria' IS DISTINCT FROM question.criteria
       )
       AND NOT EXISTS (
           SELECT 1
             FROM decisions.items other
             JOIN decisions.opportunities o ON o.id = other.opportunity_id
            WHERE other.item_key = d.item_key AND other.id <> d.item_id AND other.axis = $3
              AND other.left_out_by IS NULL AND o.point = $1 AND o.variant = $2
              AND o.origin = 'live' AND o.mode = 'on' AND o.eligibility = 'eligible'
              AND o.first_asked_at <= $5
       )
     ORDER BY d.item_id, l.writer <> 'operator', l.id
), families AS MATERIALIZED (
    SELECT s.session_id, decisions.learning_group(s.session_id) AS family
      FROM (SELECT session_id FROM due WHERE session_id IS NOT NULL
            UNION
            SELECT session_id FROM aligned WHERE session_id IS NOT NULL) s
)
SELECT d.item_id, d.item_key, d.first_asked_at, d.target_type = 'yes_no' AS yes_no,
       array_remove(ARRAY[f.family, l.group_key, d.group_key], NULL) AS group_keys,
       l.id AS example_id, coalesce(c.answer, r.answer) AS answer,
       CASE WHEN c.answer IS NOT NULL AND c.status IN ('delivered', 'no_action')
            THEN c.effective ELSE r.answer END AS effective,
       CASE WHEN r.answer IS NOT NULL THEN 'replayed' ELSE c.status END AS status
  FROM due d
  LEFT JOIN aligned l ON l.item_id = d.item_id
  LEFT JOIN families f ON f.session_id = coalesce(d.session_id, l.session_id)
  LEFT JOIN LATERAL (
      SELECT min(w.item_id) AS item_id,
             CASE WHEN bool_and(e.overridden_by IS NULL AND w.answer IS NOT NULL)
                       AND min(w.answer) = max(w.answer)
                  THEN min(w.answer) END AS answer,
             CASE WHEN bool_or(e.overridden_by IS NOT NULL) THEN 'overridden'
                  WHEN min(e.status) = max(e.status) AND bool_and(e.status IS NOT NULL)
                  THEN min(e.status) END AS status,
             CASE WHEN min(e.effective #>> '{}') = max(e.effective #>> '{}')
                   AND bool_and(coalesce(jsonb_typeof(e.effective) IN ('string', 'boolean', 'number'), false))
                  THEN min(e.effective #>> '{}') END AS effective
        FROM decisions.attempt_answers w
        JOIN decisions.attempts a ON a.id = w.attempt_id
        LEFT JOIN decisions.effects e ON e.attempt_id = a.id AND e.item_id = w.item_id
                                     AND e.decided_at <= $5
                                     AND (e.delivered_at IS NULL OR e.delivered_at <= $5)
       WHERE w.item_id = d.item_id
         AND w.decides AND w.set_aside_by IS NULL
         AND a.role = 'active' AND a.outcome IN ('answered', 'partly_answered')
         AND a.asked_at <= $5 AND $6 <> ''
         AND (a.answerer_revision = $6 OR starts_with(a.answerer_revision, $6 || '+'))
         AND CASE WHEN $7 THEN a.origin = 'rule' AND w.method = 'rule'
                  ELSE a.origin <> 'rule' AND w.method = 'local_model' END
      HAVING count(*) > 0
  ) c ON true
  LEFT JOIN decisions.learning_replays r ON NOT $7 AND c.item_id IS NULL
                                        AND r.example_id = l.id AND r.model = $8
                                        AND r.error IS NULL
 ORDER BY d.first_asked_at, d.item_id
