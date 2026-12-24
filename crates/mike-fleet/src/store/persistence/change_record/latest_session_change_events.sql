-- The session's own events are read first, by the index on session_id. With ORDER BY and LIMIT in the
-- same step the planner may walk the whole checkout back to a session that changed nothing lately.
WITH own AS MATERIALIZED (
    SELECT o.id
      FROM workspace.change_events o
     WHERE o.checkout = $1
       AND o.session_id = $2
       AND o.kind = ANY($3::text[])
), newest AS (
    SELECT own.id
      FROM own
     ORDER BY own.id DESC
     LIMIT $4
)
SELECT e.id, e.project_id, e.checkout, e.at, e.kind, e.session_id, e.run_id, e.task,
       e.paths, e.subject, e.detail, e.before_sha, e.after_sha
  FROM newest
  JOIN workspace.change_events e ON e.id = newest.id
 ORDER BY e.id DESC
