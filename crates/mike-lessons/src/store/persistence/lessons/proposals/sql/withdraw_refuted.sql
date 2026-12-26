WITH refuted AS MATERIALIZED (
    SELECT evidence_id, lesson_id, proof FROM memory.refuted_lesson_evidence_v
), weighed AS (
    SELECT e.lesson_id, min(r.proof) AS proof
      FROM memory.lesson_proposal_evidence e
      LEFT JOIN refuted r ON r.evidence_id = e.id
     WHERE e.lesson_id IN (SELECT lesson_id FROM refuted)
     GROUP BY e.lesson_id
    HAVING count(*) = count(r.evidence_id)
), due AS (
    SELECT l.id, l.stage_id, w.proof
      FROM weighed w
      JOIN memory.lessons l ON l.id = w.lesson_id
     WHERE l.archived_at IS NULL
       FOR UPDATE OF l
), kept AS (
    INSERT INTO memory.lesson_withdrawals (lesson_id, stage_id, proof)
    SELECT id, stage_id, proof FROM due
    ON CONFLICT (lesson_id) DO UPDATE
       SET stage_id = EXCLUDED.stage_id, proof = EXCLUDED.proof, withdrawn_at = now(),
           restored_at = NULL, restored_by = NULL
), named AS (
    INSERT INTO memory.lesson_refutations (evidence_id, proof, lesson_id)
    SELECT r.evidence_id, r.proof, d.id FROM due d JOIN refuted r ON r.lesson_id = d.id
    ON CONFLICT (evidence_id, proof) DO UPDATE
       SET lesson_id = EXCLUDED.lesson_id, withdrawn_at = EXCLUDED.withdrawn_at
)
UPDATE memory.lessons l
   SET stage_id = s.id, archived_at = now(), archived_reason_id = r.id
  FROM due d, memory.lesson_stages s, memory.lesson_archived_reasons r
 WHERE l.id = d.id AND s.code = 'archived' AND r.code = 'correction_withdrawn'
