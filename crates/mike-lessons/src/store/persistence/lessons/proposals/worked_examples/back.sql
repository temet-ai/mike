UPDATE memory.lessons l
   SET consolidation_count = consolidation_count + 1, last_consolidated_at = now()
  FROM memory.lesson_sources so
 WHERE so.id = l.source_id AND so.code = 'worked_example'
   AND l.id = $1
   AND l.project_id = $2
   AND l.archived_at IS NULL
   AND l.retired_at IS NULL
