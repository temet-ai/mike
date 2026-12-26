WITH supplied AS (
    SELECT i.lesson_id, i.session_id, i.supplied_at, i.supplied_at >= $1 AS in_window,
           CASE WHEN v.hand_checked_at < $2 THEN v.hand_verdict
                WHEN v.judged_at < $2 AND decisions.verdict_writer(v.model, false) <> 'our_model'
                THEN v.verdict END AS verdict
      FROM memory.supplied_items i
      LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
     WHERE i.item_kind = 'lesson' AND i.supplied_at < $2
       AND i.lesson_id IN (SELECT w.lesson_id FROM memory.supplied_items w
                            WHERE w.item_kind = 'lesson' AND w.supplied_at >= $1 AND w.supplied_at < $2)
), replaced AS (
    SELECT DISTINCT ON (r.to_lesson_id) r.to_lesson_id AS lesson_id, r.from_lesson_id AS replacement_id,
           coalesce(r.decided_at, r.created_at) AS replaced_at
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id
      JOIN memory.lesson_relation_statuses s ON s.id = r.status_id
     WHERE k.code = 'supersedes' AND s.code = 'confirmed' AND coalesce(r.decided_at, r.created_at) < $2
     ORDER BY r.to_lesson_id, coalesce(r.decided_at, r.created_at)
), counted AS (
    SELECT s.lesson_id,
           count(*) FILTER (WHERE s.in_window) AS supplies,
           count(DISTINCT s.session_id) FILTER (WHERE s.in_window) AS sessions,
           count(*) FILTER (WHERE s.verdict IN ('used', 'came_back')) AS used,
           count(*) FILTER (WHERE s.verdict = 'came_back') AS disputed,
           count(*) FILTER (WHERE s.verdict = 'corrected_anyway') AS corrected_anyway,
           count(*) FILTER (WHERE s.verdict = 'ignored') AS ignored,
           count(*) FILTER (WHERE s.verdict = 'not_applicable') AS not_applicable,
           count(*) FILTER (WHERE s.verdict IS NULL) AS unjudged,
           count(*) FILTER (WHERE s.in_window AND s.supplied_at > r.replaced_at) AS supplies_after_replacement,
           max(s.supplied_at) AS last_supplied_at
      FROM supplied s
      LEFT JOIN replaced r ON r.lesson_id = s.lesson_id
     GROUP BY s.lesson_id
)
SELECT c.lesson_id, l.session_id, l.created_at AS saved_at, p.project_path AS project,
       r.replacement_id, c.supplies, c.sessions, c.used, c.disputed, c.corrected_anyway, c.ignored, c.not_applicable, c.unjudged,
       c.supplies_after_replacement, c.last_supplied_at
  FROM counted c
  JOIN memory.lessons l ON l.id = c.lesson_id
  LEFT JOIN projects.projects p ON p.id = l.project_id
  LEFT JOIN replaced r ON r.lesson_id = c.lesson_id
 ORDER BY c.sessions DESC, c.lesson_id
