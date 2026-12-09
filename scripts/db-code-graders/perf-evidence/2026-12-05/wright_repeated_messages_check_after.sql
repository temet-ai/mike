WITH recent AS (
    SELECT m.id, m.message_sha256, m.byte_size
      FROM messages.messages m
     WHERE m.last_seen >= now() - make_interval(hours => ('{"window_hours": 6, "min_repeats": 50, "max_repeat_share": 0.1}'::jsonb->>'window_hours')::int)
),
first_use AS (
    SELECT recent.id AS message_id, f.request_id
      FROM recent
      CROSS JOIN LATERAL (
          SELECT rm.request_id
            FROM requests.messages rm
           WHERE rm.message_id = recent.id
           ORDER BY rm.request_id
           LIMIT 1
      ) f
),
copies AS (
    SELECT recent.id, recent.message_sha256, recent.byte_size, q.session_id, q.id AS request_id,
           coalesce(pr.code, 'none') AS rule,
           row_number() OVER (PARTITION BY q.session_id, recent.message_sha256 ORDER BY recent.id) AS copy
      FROM recent
      JOIN first_use f ON f.message_id = recent.id
      JOIN requests.requests q ON q.id = f.request_id
      LEFT JOIN requests.predecessor_rules pr ON pr.id = q.predecessor_rule_id
),
grouped AS (
    SELECT rule,
           count(*) AS stored,
           count(*) FILTER (WHERE copy > 1) AS repeats,
           coalesce(sum(byte_size) FILTER (WHERE copy > 1), 0) AS repeat_bytes,
           count(DISTINCT session_id) FILTER (WHERE copy > 1) AS sessions,
           (array_agg(request_id ORDER BY id DESC) FILTER (WHERE copy > 1))[1] AS last_request_id
      FROM copies
     GROUP BY rule
)
SELECT 'message_store'::text AS scope,
       'repeated messages: ' || rule AS resource,
       jsonb_build_object(
           'window', ('{"window_hours": 6, "min_repeats": 50, "max_repeat_share": 0.1}'::jsonb->>'window_hours') || ' hours',
           'predecessor_rule', rule,
           'stored', stored,
           'repeats', repeats,
           'repeat_share', round(repeats::numeric / greatest(stored, 1), 3),
           'repeat_bytes', repeat_bytes,
           'sessions', sessions,
           'last_request_id', last_request_id
       ) AS evidence
  FROM grouped
 WHERE repeats >= ('{"window_hours": 6, "min_repeats": 50, "max_repeat_share": 0.1}'::jsonb->>'min_repeats')::int
   AND repeats::numeric / greatest(stored, 1) >= ('{"window_hours": 6, "min_repeats": 50, "max_repeat_share": 0.1}'::jsonb->>'max_repeat_share')::numeric
 ORDER BY repeats DESC, resource
 LIMIT 200;
