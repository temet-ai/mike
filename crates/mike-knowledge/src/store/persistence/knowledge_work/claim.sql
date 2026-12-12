WITH due AS (
    SELECT w.id FROM state.knowledge_work w
     WHERE w.machine_uuid = $1 AND NOT w.retired AND w.due_at <= now()
       AND EXISTS (SELECT 1 FROM state.boots b WHERE b.id = $2 AND b.machine_uuid = $1
                    AND b.stopped_at IS NULL)
     ORDER BY w.due_at, w.id LIMIT $3 FOR UPDATE OF w SKIP LOCKED
), claimed AS (
    UPDATE state.knowledge_work w SET fence = fence + 1, boot_id = $2,
        expires_at = now() + interval '2 minutes', due_at = now() + interval '2 minutes',
        reason = CASE WHEN expires_at IS NOT NULL THEN 'expired'
                      WHEN audit_at <= now() THEN 'content audit'
                      WHEN pending = processed THEN 'reconcile' ELSE reason END,
        pending = greatest(pending, processed + 1)
    FROM due WHERE w.id = due.id RETURNING w.*
)
SELECT w.id, w.machine_uuid, w.location_uuid, w.source_uuid, w.purpose,
       w.pending, w.spec_version, w.fence, w.boot_id, w.reason, w.dirty,w.checkout_cache,
       w.audit_at <= now() AS audit, w.specification, w.indexed_generation,
       l.root_path AS checkout, s.generation, r.effective_root, s.scan_fingerprint,
       s.scan_fingerprint_generation, s.last_failure_generation, s.last_failure
FROM claimed w
LEFT JOIN projects.locations l ON l.location_uuid = w.location_uuid AND l.machine_uuid = w.machine_uuid
LEFT JOIN memory.knowledge_sources s ON s.source_uuid = w.source_uuid
    AND (s.location_uuid = l.location_uuid OR s.machine_uuid = w.machine_uuid)
LEFT JOIN memory.knowledge_source_roots r ON r.source_uuid = s.source_uuid
ORDER BY w.id
