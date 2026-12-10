SELECT root_path FROM memory.knowledge_sources
 WHERE name = 'skills' AND (location_uuid = NULL::uuid OR machine_uuid = '0b302364-c161-47e5-8a34-62be46ac12d5'::uuid);
