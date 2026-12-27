WITH settled AS MATERIALIZED (
    SELECT q.change_event_id, q.settled_at, q.edits_from, q.shells_from, q.changed_at,
           e.checkout, e.paths[1] AS path, e.before_sha, e.after_sha
      FROM workspace.change_author_questions q
      JOIN workspace.change_events e ON e.id = q.change_event_id
     WHERE q.machine_uuid = $1
       AND e.kind IN ('edit', 'shell_change')
       AND (q.settled_at, q.change_event_id) > ($2::timestamptz, $3::bigint)
       AND q.settled_at <= $4
     ORDER BY q.settled_at, q.change_event_id
     LIMIT $5
)
SELECT s.change_event_id, s.settled_at, s.edits_from, s.shells_from, s.changed_at,
       s.checkout, s.path, s.before_sha, s.after_sha,
       d.decided_at, d.options AS offered, d.features, d.incumbent,
       d.decided_at IS NOT NULL AND (
           EXISTS (SELECT 1 FROM tools.uses u
                    WHERE u.file_path = s.checkout || '/' || s.path
                      AND u.tool_name IN ('Edit', 'Write', 'MultiEdit')
                      AND u.created_at BETWEEN s.edits_from AND s.changed_at + interval '1 minute')
           OR EXISTS (SELECT 1 FROM tools.uses u
                       WHERE u.session_id = ANY(d.sessions)
                         AND u.tool_name = 'Bash'
                         AND u.created_at BETWEEN s.shells_from - interval '1 hour' AND s.changed_at
                         AND strpos(u.input ->> 'command', '<<') > 0
                         AND strpos(u.input ->> 'command', regexp_replace(s.path, '^.*/', '')) > 0)
       ) AS has_a_write
  FROM settled s
  LEFT JOIN LATERAL (
       SELECT i.decided_at, i.options, i.features -> i.question_key AS features,
              ARRAY(SELECT substring(o FROM 2)::bigint
                      FROM jsonb_array_elements_text(i.options) o
                     WHERE o ~ '^s[0-9]+$') AS sessions,
              decisions.acted_on(i.question, i.effective) AS incumbent
         FROM decisions.decided_items i
        WHERE i.point = 'change_author'
          AND i.variant = $6
          AND i.axis = 'who'
          AND i.item_key = 'change:' || s.change_event_id
          AND i.eligibility = 'eligible'
        ORDER BY i.item_id DESC
        LIMIT 1) d ON true
 ORDER BY s.settled_at, s.change_event_id
