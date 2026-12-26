WITH named AS (
    UPDATE workspace.change_events
       SET session_id = $2,
           kind = $3,
           detail = (detail - 'candidates') || $4::jsonb
     WHERE id = $1
    RETURNING id
)
UPDATE workspace.change_author_questions q
   SET settled_at = $5
  FROM named
 WHERE q.change_event_id = named.id
