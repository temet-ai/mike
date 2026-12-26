-- The newest wording of each version: the present ones, and the replaced ones that were asked since $3.
-- Of the newest five decisions of a version, one that may show its text comes first. When none may, only the
-- types of the questions are sent, with the reason.
WITH versions AS (
    SELECT unnest($2::text[]) AS question_set
    UNION
    SELECT r.question_set
      FROM decisions.records r
     WHERE r.point = $1 AND r.created_at >= $3 AND r.mode IN ('on', 'shadow')
)
SELECT n.question_set, n.hash, n.last_at, n.record_id, n.text_held,
       CASE WHEN n.text_held IS NULL THEN n.questions
            ELSE (SELECT coalesce(jsonb_object_agg(q.key, jsonb_build_object('type', q.value -> 'type')), '{}')
                    FROM jsonb_each(CASE jsonb_typeof(n.questions) WHEN 'object' THEN n.questions END) q)
            END AS questions
  FROM versions v
 CROSS JOIN LATERAL (
       SELECT r.*, held.why AS text_held, max(r.at) OVER () AS last_at
         FROM (SELECT r.question_set, r.question_set_hash AS hash, r.created_at AS at, r.id AS record_id,
                      r.questions
                 FROM decisions.records r
                WHERE r.point = $1 AND r.question_set = v.question_set AND r.mode IN ('on', 'shadow')
                  AND r.created_at >= now() - interval '90 days'
                ORDER BY r.created_at DESC LIMIT 5) r
        CROSS JOIN LATERAL (SELECT decisions.why_text_is_held(r.record_id) AS why) held
        ORDER BY held.why IS NULL DESC, r.at DESC LIMIT 1) n
 ORDER BY n.question_set
