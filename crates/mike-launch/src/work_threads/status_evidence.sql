WITH suggested AS (
    SELECT f.thread_id, f.created_at, f.data ->> 'suggested_status' AS status
      FROM work.thread_log f
     WHERE f.kind = 'finding'
       AND f.data ->> 'point' = 'thread_status'
),
status_changes AS (
    SELECT l.thread_id, l.created_at, l.data ->> 'status' AS was
      FROM work.thread_log l
     WHERE l.kind = 'state-replaced'
       AND l.data ? 'status'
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
    SELECT r.thread_id, r.kept, NULL::text AS ended_as, false AS ended_later, r.created_at AS known_at,
           'thread_log:' || r.id AS event, r.set_at
      FROM replaced r
      JOIN work.threads t ON t.id = r.thread_id
     WHERE r.set_at >= $1
       AND (r.next_replaced IS NOT NULL OR t.status IN ('active', 'implementing', 'review'))
       AND r.created_at <= r.set_at + interval '14 days'
       -- A thread that was closed on this state and opened again may have got new work. That does not show
       -- that the old work was unfinished.
       AND NOT EXISTS (SELECT 1 FROM status_changes c
                        WHERE c.thread_id = r.thread_id
                          AND c.was IN ('done', 'parked')
                          AND c.created_at BETWEEN r.set_at AND r.created_at)
),
newest AS (
    SELECT t.id AS thread_id, t.status, s.updated_at AS set_at, to_jsonb(s) AS kept,
           GREATEST(s.updated_at, COALESCE(closed.at, t.updated_at)) AS ended_at
      FROM work.threads t
      JOIN work.thread_state s ON s.thread_id = t.id
      LEFT JOIN LATERAL (
           SELECT max(c.created_at) AS at
             FROM status_changes c
            WHERE c.thread_id = t.id
              AND c.created_at >= s.updated_at) closed ON true
     WHERE t.status IN ('done', 'parked')
       AND s.updated_at >= $1
),
ended AS (
    SELECT n.thread_id, n.kept, n.status AS ended_as,
           n.ended_at > n.set_at + interval '5 seconds' AS ended_later,
           CASE WHEN n.ended_at > n.set_at + interval '5 seconds' THEN n.ended_at ELSE n.set_at END AS known_at,
           'thread_state:' || n.thread_id || '@' || extract(epoch FROM n.set_at)::bigint AS event,
           n.set_at
      FROM newest n
),
kept AS (
    SELECT * FROM continued
     UNION ALL
    SELECT * FROM ended
),
named AS (
    SELECT k.*, 'thread:' || k.thread_id || '/state:' || (extract(epoch FROM k.set_at) * 1000000)::bigint AS item_key
      FROM kept k
),
did AS MATERIALIZED (
    -- What mike did with its own answer about the same state, for the comparison with a fit.
    SELECT DISTINCT ON (d.item_key, d.axis) d.item_key, d.axis, d.effective #>> '{}' AS answer
      FROM decisions.decided_items d
     WHERE d.item_key = ANY (ARRAY(SELECT n.item_key FROM named n))
       AND d.point = 'thread_status'
       AND d.eligibility = 'eligible'
       AND d.left_out_by IS NULL
       AND d.effective IS NOT NULL
     ORDER BY d.item_key, d.axis, d.decided_at DESC, d.item_id DESC
),
answered AS (
    SELECT did.item_key, jsonb_object_agg(did.axis, did.answer) AS answers
      FROM did
     GROUP BY did.item_key
)
SELECT t.id, t.slug, t.title, t.goal, t.status, t.branch, t.worktree, t.last_session_uuid,
       t.source_path, t.parse_error, t.created_at, t.updated_at,
       k.kept, k.ended_as, k.ended_later, k.known_at, k.event,
       jsonb_build_array(decisions.learning_origin(
           split_part(k.event, ':', 1), split_part(k.event, ':', 2))) AS origins,
       COALESCE(a.answers, '{}') AS answered
  FROM named k
  JOIN work.threads t ON t.id = k.thread_id
  LEFT JOIN answered a ON a.item_key = k.item_key
 -- Whoever gave the thread the status that mike had suggested may have followed the suggestion. Work that
 -- went on, or another status, did not.
 WHERE NOT EXISTS (SELECT 1 FROM suggested s
                    WHERE s.thread_id = k.thread_id
                      AND COALESCE(s.status, k.ended_as) = k.ended_as
                      AND s.created_at <= k.known_at
                      AND s.created_at >= k.set_at - interval '1 day')
 ORDER BY k.thread_id, k.set_at
