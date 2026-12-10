SELECT r.id
  FROM memory.knowledge_sources s
  JOIN projects.locations l ON l.location_uuid = s.location_uuid
  JOIN memory.knowledge_sources m ON m.machine_uuid = l.machine_uuid
                                 AND m.name = s.name
                                 AND m.root_path = s.root_path
  JOIN memory.knowledge_documents d ON d.source_uuid = s.source_uuid
  JOIN memory.knowledge_revisions r ON r.document_uuid = d.document_uuid
 WHERE s.name = 'skills';
