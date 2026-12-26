WITH commits AS (
    SELECT DISTINCT p.path, 's' || e.session_id AS session, e.at, e.detail ->> 'sha' AS sha
      FROM workspace.change_events e
     CROSS JOIN LATERAL unnest(e.paths) AS p(path)
     WHERE e.kind = 'commit'
       AND e.session_id IS NOT NULL
       AND e.at >= now() - interval '2 days'
       AND e.detail ? 'named_by_tool_use_id'
),
asked AS (
    SELECT r.id AS record_id, r.created_at, r.answers, r.thresholds,
           r.state -> 'candidate_sessions' AS sessions, f.path,
           CASE f.n WHEN 1 THEN '' ELSE '_' || f.n END AS suffix
      FROM decisions.records r
     CROSS JOIN LATERAL jsonb_array_elements_text(
               coalesce(r.state -> 'changed_files', jsonb_build_array(r.state -> 'changed_file')))
           WITH ORDINALITY AS f(path, n)
     WHERE r.point = 'change_author'
       AND r.created_at >= now() - interval '2 days'
       AND r.created_at < now() - interval '15 minutes'
       AND r.answers IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                        WHERE o.record_id = r.id AND o.label_source = 'committed_soon_after')
),
written AS (
    SELECT a.record_id, a.path, a.suffix, min(c.session) AS session, min(c.sha) AS sha
      FROM asked a
      JOIN commits c
        ON c.path = a.path
       AND c.at > a.created_at
       AND c.at <= a.created_at + interval '15 minutes'
     GROUP BY a.record_id, a.path, a.suffix, a.sessions
    HAVING count(DISTINCT c.session) = 1
       AND a.sessions @> jsonb_build_array(jsonb_build_object('id', min(c.session)))
),
named AS (
    SELECT w.record_id, w.path, w.session, w.sha,
           CASE WHEN (a.answers -> ('who' || w.suffix) -> 'probabilities'
                        ->> (a.answers -> ('who' || w.suffix) ->> 'choice'))::float8
                     >= (a.thresholds ->> 'pick_at')::float8
                 AND coalesce((a.answers -> ('writes' || w.suffix) ->> 'noul')::float8
                              >= (a.thresholds ->> 'writes_at')::float8, true)
                THEN a.answers -> ('who' || w.suffix) ->> 'choice'
                ELSE 'unknown' END AS picked
      FROM written w
      JOIN asked a USING (record_id, path, suffix)
)
INSERT INTO decisions.outcomes (record_id, label, label_source, evidence)
SELECT n.record_id,
       CASE WHEN bool_and(n.picked = n.session) THEN 'right' ELSE 'wrong' END,
       'committed_soon_after',
       jsonb_build_object('files', jsonb_agg(jsonb_build_object(
           'path', n.path, 'committed_by', n.session, 'sha', n.sha, 'picked', n.picked)
           ORDER BY n.path))
  FROM named n
 WHERE n.picked <> 'unknown'
 GROUP BY n.record_id
ON CONFLICT (record_id, label_source, label) DO NOTHING
