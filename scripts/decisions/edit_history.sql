-- Only path hashes, never commands or file content. Partition by the first instant at
-- which the captured tool use and its successful result were both available.
WITH attempts AS MATERIALIZED (
    SELECT u.id, u.session_id, u.request_id, u.created_at, u.file_path, u.tool_name,
           s.machine_uuid, s.project_id
    FROM tools.uses u
    JOIN sessions.sessions s ON s.id = u.session_id
    JOIN projects.projects p ON p.id = s.project_id
    WHERE u.created_at >= :'start'::timestamptz
      AND u.created_at < :'end'::timestamptz
      AND p.project_path = :'project'
      AND s.machine_uuid IS NOT NULL
      AND u.tool_name IN ('Read', 'Edit', 'Write', 'MultiEdit')
      AND u.file_path LIKE '/%'
), receipts AS MATERIALIZED (
    SELECT a.id, min(greatest(t.created_at, captured.persisted_at)) AS received, bool_and(t.is_error IS FALSE) AS ok
    FROM attempts a
    JOIN tools.results t ON t.tool_use_id = a.id AND t.session_id = a.session_id
    JOIN requests.requests captured ON captured.id = t.request_id AND captured.persisted_at IS NOT NULL
    WHERE t.created_at >= :'start'::timestamptz AND t.created_at < :'cutoff'::timestamptz
    GROUP BY a.id
)
SELECT a.id, a.session_id, a.machine_uuid, a.project_id,
       extract(epoch FROM a.created_at) AS started,
       extract(epoch FROM greatest(t.received, r.persisted_at, r.completed_at)) AS known,
       md5(a.file_path) AS path, md5(regexp_replace(a.file_path, '/[^/]+$', '')) AS folder,
       (a.tool_name <> 'Read')::integer AS edit
FROM attempts a
JOIN receipts t ON t.id = a.id
JOIN requests.requests r ON r.id = a.request_id
WHERE t.ok AND t.received >= a.created_at AND r.persisted_at IS NOT NULL
  AND greatest(t.received, r.persisted_at, r.completed_at) < :'cutoff'::timestamptz
ORDER BY a.created_at, a.id;
