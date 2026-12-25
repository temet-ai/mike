-- The shared lessons that one of the user's own rules, loaded by every session on machine $1, already
-- says. Such a lesson belongs to no project or to the machine's home folder, and no checkout ever had
-- a rule file of that name, or the lesson could mean that one. Nor may another machine have a rule of
-- that name with other text, as it is not known which of the two says it. A rule with `paths` is loaded
-- for some files only, and a file whose last scan failed may be gone: neither covers a lesson, and nor
-- does a skill, an agent or a memory file.
WITH home AS MATERIALIZED (
    SELECT loc.location_uuid, loc.machine_uuid, coalesce(p.merged_into_id, p.id) AS project_id
      FROM memory.knowledge_sources own
      JOIN projects.locations loc ON loc.machine_uuid = own.machine_uuid
                                 AND own.root_path = rtrim(loc.root_path, '/') || '/.claude/rules'
      JOIN projects.projects p ON p.id = loc.project_id
     WHERE own.name = 'rules'
), cited AS MATERIALIZED (
    SELECT l.id, coalesce(p.merged_into_id, p.id) AS project_id, l.placement_covered_by AS path
      FROM memory.lessons l
      JOIN projects.projects p ON p.id = l.project_id
      JOIN memory.lesson_placements pl ON pl.id = l.placement_id AND pl.code = 'nowhere'
     WHERE l.archived_at IS NULL AND l.retired_at IS NULL
       AND l.topic LIKE 'shared:%'
       AND l.placement_covered_by LIKE '.claude/rules/%'
)
SELECT c.id AS "lesson_id!"
  FROM cited c
  JOIN memory.knowledge_sources s ON s.machine_uuid = $1 AND s.name = 'rules'
                                 AND s.last_failure_generation IS DISTINCT FROM s.generation
  JOIN memory.knowledge_documents d ON d.source_uuid = s.source_uuid AND d.deleted_at IS NULL
                                   AND d.relative_path = substr(c.path, length('.claude/rules/') + 1)
  JOIN memory.knowledge_revisions r ON r.id = d.current_revision AND NOT r.metadata ? 'paths'
 WHERE (c.project_id = projects.sentinel_id()
        OR c.project_id IN (SELECT h.project_id FROM home h WHERE h.machine_uuid = $1))
   AND NOT EXISTS (
       SELECT 1
         FROM memory.knowledge_sources o
         JOIN memory.knowledge_documents od ON od.source_uuid = o.source_uuid AND od.relative_path = c.path
        WHERE o.name = 'instructions'
          AND NOT EXISTS (SELECT 1 FROM home h WHERE h.location_uuid = o.location_uuid))
   AND NOT EXISTS (
       SELECT 1
         FROM memory.knowledge_sources x
         JOIN memory.knowledge_documents xd ON xd.source_uuid = x.source_uuid
                                           AND xd.relative_path = d.relative_path
         JOIN memory.knowledge_revisions xr ON xr.id = xd.current_revision
        WHERE x.name = 'rules' AND xr.content_hash <> r.content_hash)
