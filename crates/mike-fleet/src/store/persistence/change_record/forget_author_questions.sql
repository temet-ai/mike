WITH forgotten AS (
    DELETE FROM workspace.change_author_questions
     WHERE machine_uuid = $1
       AND changed_at < $2::timestamptz - interval '3 days'
    RETURNING change_event_id, settled_at
)
UPDATE workspace.change_events e
   SET detail = (e.detail - 'folders') || '{"author": "unknown"}'::jsonb
  FROM forgotten f
 WHERE e.id = f.change_event_id
   AND f.settled_at IS NULL
