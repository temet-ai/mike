WITH withdrawn AS (
    SELECT l.id, l.project_id, btrim(l.text) AS text, l.placement_covered_by
      FROM memory.lessons l WHERE l.id = ANY($1)
), newest_skill AS (
    SELECT DISTINCT ON (d.project_id, d.folder) d.project_id, d.folder, d.lesson_ids
      FROM memory.skill_drafts d
     WHERE d.project_id IN (SELECT project_id FROM withdrawn)
       AND ((d.status = 'accepted' AND d.review IS NULL) OR d.review = 'approved')
     ORDER BY d.project_id, d.folder, d.lesson_watermark DESC, d.revision DESC
)
SELECT w.id AS lesson_id, r.covered_by AS place
  FROM withdrawn w JOIN memory.lesson_routes r ON r.lesson_id = w.id
 WHERE r.covered_by IS NOT NULL
UNION
SELECT w.id, w.placement_covered_by FROM withdrawn w WHERE w.placement_covered_by IS NOT NULL
UNION
SELECT w.id, 'skill ' || d.folder
  FROM withdrawn w JOIN newest_skill d ON d.project_id = w.project_id AND w.id = ANY(d.lesson_ids)
UNION
SELECT w.id, d.relative_path
  FROM withdrawn w
  JOIN projects.locations l ON l.project_id = w.project_id AND l.gone_at IS NULL
  JOIN memory.knowledge_sources s ON s.location_uuid = l.location_uuid AND s.name = 'instructions'
  JOIN memory.knowledge_documents d ON d.source_uuid = s.source_uuid AND d.deleted_at IS NULL
  JOIN memory.knowledge_revisions r ON r.id = d.current_revision
 WHERE d.relative_path <> $2 AND strpos(r.body, w.text) > 0
 ORDER BY 1, 2
