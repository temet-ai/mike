WITH marked AS (
    UPDATE workspace.change_events
       SET session_id = NULL,
           kind = $2,
           detail = detail || $3::jsonb
     WHERE id = $1
    RETURNING id
)
INSERT INTO workspace.change_author_questions
       (change_event_id, machine_uuid, edits_from, shells_from, changed_at, ask_after)
SELECT id, $4, $5, $6, $7, $8
  FROM marked
ON CONFLICT (change_event_id) DO UPDATE
   SET ask_after = excluded.ask_after,
       settled_at = NULL
