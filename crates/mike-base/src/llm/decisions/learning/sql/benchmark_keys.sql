WITH rows AS MATERIALIZED (
    SELECT e.id, e.item_key, e.axis, e.group_key, e.session_id, e.decided_at
      FROM decisions.learning_evidence e
     WHERE e.point = $1 AND e.variant = $2 AND e.axis = $3
), kept AS MATERIALIZED (
    SELECT r.id, i.id AS item_id, i.target_type, i.options, o.project_id,
           coalesce(i.session_id, o.session_id) AS session_id,
           o.first_asked_at BETWEEN r.decided_at - interval '1 minute'
                                AND r.decided_at + interval '1 minute' AS same_moment
      FROM rows r
      JOIN decisions.items i ON i.item_key = r.item_key AND i.axis = r.axis
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
     WHERE o.point = $1 AND o.variant = $2
), projects AS (
    SELECT said.id, min(coalesce(p.merged_into_id, p.id)) AS project
      FROM (SELECT id, substring(item_key FROM '^(?:topics|recall):([0-9]{1,18})/')::bigint AS project_id
              FROM rows
            UNION
            SELECT id, project_id FROM kept
            UNION
            SELECT of_session.id, s.project_id
              FROM (SELECT id, session_id FROM rows UNION SELECT id, session_id FROM kept) of_session
              JOIN sessions.sessions s ON s.id = of_session.session_id
             WHERE s.project_resolution <> 'unresolved') said
      JOIN projects.projects p ON p.id = said.project_id
     GROUP BY said.id
    HAVING count(DISTINCT coalesce(p.merged_into_id, p.id)) = 1
), catalogs AS (
    SELECT k.id, min(offered.list) AS catalog
      FROM kept k
     CROSS JOIN LATERAL (
           SELECT md5(string_agg(option, E'\n' ORDER BY option)) AS list
             FROM jsonb_array_elements_text(
                      CASE WHEN jsonb_typeof(k.options) = 'array' THEN k.options ELSE '[]' END) option) offered
     WHERE k.same_moment AND k.target_type = 'choice' AND offered.list IS NOT NULL
     GROUP BY k.id
    HAVING count(DISTINCT offered.list) = 1
), jev AS (
    SELECT k.id,
           min(w.answer) FILTER (WHERE k.same_moment) AS answer,
           count(DISTINCT w.answer) FILTER (WHERE k.same_moment) AS different
      FROM kept k
      JOIN decisions.attempt_answers w
        ON w.item_id = k.item_id AND w.method = 'outside_model' AND w.answer IS NOT NULL
      JOIN decisions.attempts a ON a.id = w.attempt_id
     WHERE a.answerer LIKE 'typesafe/jev%' AND a.outcome IN ('answered', 'partly_answered')
     GROUP BY k.id
)
SELECT r.id, projects.project,
       coalesce(substring(r.group_key FROM '^lesson_family:([0-9]{1,18})$'),
                substring(r.item_key FROM '(?:^|/)lesson:([0-9]{1,18})(?:/|$)'))::bigint AS lesson,
       catalogs.catalog,
       CASE WHEN jev.different = 1 THEN jev.answer END AS jev,
       coalesce(jev.different > 1, false) AS jev_disagrees,
       coalesce(jev.different = 0, false) AS jev_at_another_moment
  FROM rows r
  LEFT JOIN projects ON projects.id = r.id
  LEFT JOIN catalogs ON catalogs.id = r.id
  LEFT JOIN jev ON jev.id = r.id
