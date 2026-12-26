DELETE FROM workspace.change_author_questions
 WHERE machine_uuid = $1
   AND changed_at < $2::timestamptz - interval '3 days'
