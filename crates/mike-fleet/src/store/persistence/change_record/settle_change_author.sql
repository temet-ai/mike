WITH open AS (
    UPDATE workspace.change_author_questions
       SET settled_at = $5
     WHERE change_event_id = $1
       AND settled_at IS NULL
    RETURNING change_event_id
)
UPDATE workspace.change_events e
   SET session_id = $2,
       kind = $3,
       detail = (e.detail - 'candidates' - 'folders') || $4::jsonb
  FROM open
 WHERE e.id = open.change_event_id
