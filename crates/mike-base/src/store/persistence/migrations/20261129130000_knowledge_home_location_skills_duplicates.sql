-- Since 5b28f9c5c (2026-11-24) the knowledge scan gives a checkout rooted at the Claude home's parent
-- (/root on core-ssh, /home/dawiddutoit, /home/unit) no `skills` source, because the machine source
-- `skills` already scans that folder. The location-owned `skills` rows registered before then were left
-- behind with their documents live: on 2026-11-29 three of them (core-ssh 2 documents, two
-- /home/dawiddutoit locations 34 each) held 70 revisions that duplicate the machine sources'
-- documents, unscanned since 2026-11-24 16:07 UTC. This removes those sources, their documents,
-- revisions, knowledge items and embedding state. A location-owned `skills` source is removed only when
-- a machine-owned `skills` source on the location's machine has the same root. Running it again
-- finds nothing.
SET LOCAL lock_timeout = '10s';

CREATE TEMP TABLE home_skills_duplicates ON COMMIT DROP AS
SELECT s.source_uuid
  FROM memory.knowledge_sources s
  JOIN projects.locations l ON l.location_uuid = s.location_uuid
  JOIN memory.knowledge_sources m ON m.machine_uuid = l.machine_uuid
                                 AND m.name = s.name
                                 AND m.root_path = s.root_path
 WHERE s.name = 'skills';

CREATE TEMP TABLE home_skills_duplicate_revisions ON COMMIT DROP AS
SELECT r.id
  FROM home_skills_duplicates x
  JOIN memory.knowledge_documents d ON d.source_uuid = x.source_uuid
  JOIN memory.knowledge_revisions r ON r.document_uuid = d.document_uuid;

DELETE FROM memory.knowledge_embedding_state e
 USING home_skills_duplicate_revisions r
 WHERE e.source_kind = 'artifact' AND e.source_id = r.id;

DELETE FROM memory.knowledge_items i
 USING home_skills_duplicate_revisions r
 WHERE i.kind = 'artifact' AND i.source_id = r.id;

SET CONSTRAINTS ALL DEFERRED;

DELETE FROM memory.knowledge_revisions r
 USING home_skills_duplicate_revisions g
 WHERE r.id = g.id;

DELETE FROM memory.knowledge_documents d
 USING home_skills_duplicates x
 WHERE d.source_uuid = x.source_uuid;

DELETE FROM memory.knowledge_sources s
 USING home_skills_duplicates x
 WHERE s.source_uuid = x.source_uuid;
