WITH given AS MATERIALIZED (
    SELECT g.n, g.session_id, g.at, g.file, left(btrim(g.text), 200) AS opening,
           split_part(g.file, '/.claude/projects/', 2) AS of_a_project
      FROM unnest($1::bigint[], $2::text[], $3::timestamptz[], $4::text[])
           WITH ORDINALITY AS g (session_id, text, at, file, n)
),
roots AS MATERIALIZED (
    SELECT DISTINCT l.project_id, l.root_path,
           regexp_replace(l.root_path, '[^a-zA-Z0-9]', '-', 'g') || '/memory/' AS memory
      FROM projects.locations l
),
nearest AS (
    SELECT g.n, r.project_id, inside.within,
           rank() OVER (PARTITION BY g.n ORDER BY length(r.root_path) DESC) AS place
      FROM given g
     CROSS JOIN roots r
     CROSS JOIN LATERAL (
           SELECT CASE WHEN starts_with(g.of_a_project, r.memory)
                       THEN substr(g.of_a_project, length(r.memory) + 1)
                       WHEN g.of_a_project = '' AND starts_with(g.file, r.root_path || '/')
                       THEN substr(g.file, length(r.root_path) + 2) END AS within) inside
     WHERE inside.within IS NOT NULL
),
owned AS (
    SELECT n, min(project_id) AS project_id, min(within) AS within
      FROM nearest
     WHERE place = 1
     GROUP BY n
    HAVING count(DISTINCT project_id) = 1
)
SELECT g.n, o.project_id, o.within,
       EXISTS (SELECT 1
                 FROM memory.supplied_items i
                 JOIN memory.lessons l ON l.id = i.lesson_id
                WHERE i.session_id = g.session_id AND i.supplied_at < g.at
                  AND left(btrim(l.text), 200) = g.opening)
    OR EXISTS (SELECT 1
                 FROM memory.lesson_placement_reviews v
                 JOIN memory.lessons l ON l.id = v.lesson_id
                WHERE v.decided_at < g.at AND left(btrim(l.text), 200) = g.opening) AS told
  FROM given g
  JOIN owned o ON o.n = g.n
 ORDER BY g.n
