WITH RECURSIVE wanted AS (
    SELECT DISTINCT id FROM unnest($2::bigint[]) AS t(id)
), by_session AS (
    SELECT i.lesson_id, i.session_id,
           bool_or(v.verdict IN ('used', 'came_back')) AS used,
           bool_or(v.verdict IN ('corrected_anyway', 'came_back')) AS corrected,
           bool_or(v.verdict = 'came_back') AS disputed,
           bool_or(v.verdict = 'ignored') AS ignored
      FROM wanted n
      JOIN memory.lessons t ON t.id = n.id
      JOIN memory.supplied_items i ON i.lesson_id = n.id
       AND regexp_replace(btrim(i.item_text), '\s+', ' ', 'g') = regexp_replace(btrim(t.text), '\s+', ' ', 'g')
      JOIN decisions.independent_supply_verdicts v ON v.supplied_item_id = i.id
      JOIN sessions.sessions s ON s.id = i.session_id
     WHERE s.project_id = $1
     GROUP BY i.lesson_id, i.session_id
), counts AS (
    SELECT lesson_id, count(*) AS judged, count(*) FILTER (WHERE used) AS used,
           count(*) FILTER (WHERE corrected) AS corrected,
           count(*) FILTER (WHERE disputed) AS disputed,
           count(*) FILTER (WHERE NOT used AND NOT corrected AND ignored) AS ignored,
           count(*) FILTER (WHERE NOT used AND NOT corrected AND NOT ignored) AS not_applicable
      FROM by_session GROUP BY lesson_id
), rewritten AS (
    SELECT r.from_lesson_id, r.to_lesson_id, r.decided_by = 'project_review' AS by_review
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
      JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'rewritten'
      JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
), chain AS (
    SELECT n.id AS lesson_id, r.to_lesson_id AS earlier, r.by_review, 1 AS depth
      FROM wanted n JOIN rewritten r ON r.from_lesson_id = n.id
    UNION ALL
    SELECT c.lesson_id, r.to_lesson_id, r.by_review, c.depth + 1
      FROM chain c JOIN rewritten r ON r.from_lesson_id = c.earlier
     WHERE c.depth < 10
), reviews AS (
    SELECT lesson_id, count(DISTINCT depth) FILTER (WHERE by_review) AS rewordings,
           min(earlier) FILTER (WHERE by_review AND depth = 1) AS replaces
      FROM chain GROUP BY lesson_id
)
SELECT l.id, l.revision, l.text, wrote.author,
       src.code = 'worked_example' OR coalesce(l.topic LIKE 'technique:%', false) AS worked_example,
       l.archived_at IS NULL AND l.retired_at IS NULL AS active,
       l.project_id IS NOT DISTINCT FROM $1 AS own,
       coalesce(c.judged, 0) AS judged, coalesce(c.used, 0) AS used,
       coalesce(c.corrected, 0) AS corrected, coalesce(c.disputed, 0) AS disputed,
       coalesce(c.ignored, 0) AS ignored, coalesce(c.not_applicable, 0) AS not_applicable,
       coalesce(v.rewordings, 0) AS rewordings, v.replaces, old.text AS replaced_text,
       coalesce(given.route = 'standing', false) AS in_rules_file,
       jsonb_build_array(l.agent_id, l.audience, l.audience_role, l.machine_uuid,
                         coalesce(l.topic LIKE 'shared:%', false))::text AS reach
  FROM wanted n
  JOIN memory.lessons l ON l.id = n.id
  JOIN memory.lesson_sources src ON src.id = l.source_id
  JOIN memory.lesson_authors($2::bigint[]) wrote ON wrote.lesson_id = l.id
  LEFT JOIN counts c ON c.lesson_id = l.id
  LEFT JOIN reviews v ON v.lesson_id = l.id
  LEFT JOIN memory.lessons old ON old.id = v.replaces
  LEFT JOIN memory.lesson_routes given ON given.lesson_id = l.id
 ORDER BY l.id
