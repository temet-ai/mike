WITH reviews AS (
    SELECT DISTINCT ON (e.axis, e.item_key, e.source_key)
           e.axis, e.item_key, e.state, e.value, e.detail, e.recorded_at, e.withdrawn, e.assisted
      FROM decisions.evidence e
     WHERE e.point = $1 AND e.source = $2
     ORDER BY e.axis, e.item_key, e.source_key, e.observation DESC
)
SELECT v.axis, v.state, v.value, (v.detail ->> 'record_id')::bigint AS record_id,
       v.detail ->> 'question_key' AS question_key, v.detail ->> 'answered' AS answered,
       v.detail ->> 'cause' AS cause, v.detail ->> 'remedy' AS remedy, v.recorded_at AS at,
       v.assisted, v.detail ->> 'reviewer' AS reviewer,
       coalesce(l.checked, 0) AS checked_after, coalesce(l."right", 0) AS right_after
  FROM reviews v
  LEFT JOIN LATERAL (
       SELECT count(DISTINCT e.item_key) AS checked,
              count(DISTINCT e.item_key) FILTER (WHERE e.incumbent = e.target) AS "right"
         FROM decisions.learning_evidence e
        WHERE e.point = $1 AND e.axis = v.axis AND e.decided_at > v.recorded_at
          AND e.incumbent IS NOT NULL) l ON true
 WHERE NOT v.withdrawn AND ($3::bigint IS NULL OR (v.detail ->> 'record_id')::bigint = $3)
 ORDER BY v.recorded_at DESC, v.item_key
 LIMIT 100
