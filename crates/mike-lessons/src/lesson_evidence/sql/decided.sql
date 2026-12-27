WITH said AS (
    SELECT DISTINCT ON (e.point, e.axis, e.item_key, e.source, e.source_key, e.source_version) e.*
      FROM decisions.evidence e
     WHERE e.point = ANY($2) AND e.source = ANY($3)
     ORDER BY e.point, e.axis, e.item_key, e.source, e.source_key, e.source_version,
              e.observation DESC
)
SELECT s.point, d.variant, s.axis, d.question_key, s.item_key, d.group_key, d.session_id,
       d.decided_at, s.available_at, s.value AS target, s.writer, s.source, s.source_version,
       s.source_key, d.answer AS incumbent, d.features
  FROM said s
  LEFT JOIN decisions.blind_checks b
    ON s.source IN ('blind_check', 'blind_check_hard')
   AND b.id = substring(s.source_key FROM '^blind_check:([0-9]{1,18})$')::bigint
  JOIN LATERAL (
        SELECT i.*
          FROM decisions.decided_items i
         WHERE i.item_key = s.item_key AND i.axis = s.axis AND i.point = s.point
           AND i.eligibility = 'eligible' AND i.left_out_by IS NULL
           AND i.decided_at <= s.observed_at
           AND (s.source NOT IN ('blind_check', 'blind_check_hard') OR i.item_id = b.item_id)
         ORDER BY i.decided_at DESC
         LIMIT 1) d ON true
 WHERE s.state = 'settled' AND NOT s.withdrawn AND NOT s.assisted AND NOT s.partial
   AND d.decided_at >= $1
 ORDER BY s.id
