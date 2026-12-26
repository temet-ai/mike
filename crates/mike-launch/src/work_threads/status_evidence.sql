WITH suggested AS (
    SELECT f.thread_id, f.created_at
      FROM work.thread_log f
     WHERE f.kind = 'finding'
       AND f.data ->> 'point' = 'thread_status'
),
replaced AS (
    SELECT l.id, l.thread_id, l.created_at, l.data AS kept,
           (l.data ->> 'updated_at')::timestamptz AS set_at,
           lead(l.id) OVER (PARTITION BY l.thread_id ORDER BY l.ord) AS next_replaced
      FROM work.thread_log l
     WHERE l.kind = 'state-replaced'
       AND l.data ? 'tldr'
       AND l.data ? 'updated_at'
),
continued AS (
    SELECT r.thread_id, r.kept, NULL::text AS ended_as, r.created_at AS known_at,
           'thread_log:' || r.id AS event, r.set_at
      FROM replaced r
      JOIN work.threads t ON t.id = r.thread_id
     WHERE r.set_at >= $1
       AND (r.next_replaced IS NOT NULL OR t.status IN ('active', 'implementing', 'review'))
       AND r.created_at <= r.set_at + interval '14 days'
),
ended AS (
    SELECT t.id AS thread_id, to_jsonb(s) AS kept, t.status AS ended_as, s.updated_at AS known_at,
           'thread_state:' || t.id || '@' || extract(epoch FROM s.updated_at)::bigint AS event,
           s.updated_at AS set_at
      FROM work.threads t
      JOIN work.thread_state s ON s.thread_id = t.id
     WHERE t.status IN ('done', 'parked')
       AND s.updated_at >= $1
       AND t.updated_at <= s.updated_at + interval '5 seconds'
),
kept AS (
    SELECT * FROM continued
     UNION ALL
    SELECT * FROM ended
)
SELECT t.id, t.slug, t.title, t.goal, t.status, t.branch, t.worktree, t.last_session_uuid,
       t.source_path, t.parse_error, t.created_at, t.updated_at,
       k.kept, k.ended_as, k.known_at, k.event,
       jsonb_build_array(decisions.learning_origin(
           split_part(k.event, ':', 1), split_part(k.event, ':', 2))) AS origins
  FROM kept k
  JOIN work.threads t ON t.id = k.thread_id
 WHERE NOT EXISTS (SELECT 1 FROM suggested s
                    WHERE s.thread_id = k.thread_id
                      AND s.created_at <= k.known_at
                      AND s.created_at >= k.set_at - interval '1 day')
 ORDER BY k.thread_id, k.set_at
