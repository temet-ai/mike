-- #719: somebody who brings a withdrawn lesson back by hand overrules the words that took it out, for good.
--
-- memory.lesson_withdrawals has one row per lesson, so it could not hold that. The next words that took the
-- lesson out replaced the row, and with it what had been overruled. And when a lesson is reworded, joined or
-- replaced, its evidence moves to the new lesson, which has no row at all.
--
--   memory.lesson_refutations         which words took out which piece of evidence, and whether a person
--                                     overruled them. It stays with the evidence, whatever lesson holds it.
--   memory.refuted_lesson_evidence_v  the evidence that is refuted now, without what was overruled.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_withdrawals ADD COLUMN IF NOT EXISTS restored_by text;
UPDATE memory.lesson_withdrawals SET restored_by = 'mike' WHERE restored_at IS NOT NULL AND restored_by IS NULL;
ALTER TABLE memory.lesson_withdrawals
    DROP CONSTRAINT IF EXISTS lesson_withdrawals_restored_by_someone,
    ADD CONSTRAINT lesson_withdrawals_restored_by_someone
        CHECK ((restored_at IS NULL) = (restored_by IS NULL) AND restored_by IN ('mike', 'person'));

COMMENT ON COLUMN memory.lesson_withdrawals.restored_by IS
    'mike: the words no longer refute every correction. person: somebody brought it back by hand, and the words that had taken it out are overruled in memory.lesson_refutations. NULL while it is out, and after a restore by hand until the next sweep.';

CREATE TABLE IF NOT EXISTS memory.lesson_refutations (
    evidence_id  bigint      NOT NULL REFERENCES memory.lesson_proposal_evidence(id) ON DELETE CASCADE,
    proof        text        NOT NULL CHECK (proof ~ '^check:[0-9]+/turn:[0-9]{1,18}$'),
    lesson_id    bigint      REFERENCES memory.lessons(id) ON DELETE SET NULL,
    withdrawn_at timestamptz NOT NULL DEFAULT now(),
    overruled_at timestamptz,
    PRIMARY KEY (evidence_id, proof)
);
CREATE INDEX IF NOT EXISTS lesson_refutations_lesson ON memory.lesson_refutations (lesson_id);

COMMENT ON TABLE memory.lesson_refutations IS
    'The operator''s words that took a lesson out, for each piece of evidence it rested on. lesson_id is the lesson that was taken out; the evidence may belong to a later one by now.';
COMMENT ON COLUMN memory.lesson_refutations.overruled_at IS
    'When mike saw that a person had brought the lesson back by hand. From then on these words refute this evidence no more.';

CREATE OR REPLACE VIEW memory.refuted_lesson_evidence_v AS
SELECT e.id AS evidence_id, e.lesson_id, k.refuted_by AS proof
  FROM memory.lesson_proposal_evidence e
  JOIN memory.interjection_kinds_v k ON k.id = e.interjection_id
 WHERE e.lesson_id IS NOT NULL
   AND k.refuted_by IS NOT NULL
   AND NOT EXISTS (SELECT 1
                     FROM memory.lesson_refutations f
                    WHERE f.evidence_id = e.id AND f.proof = k.refuted_by AND f.overruled_at IS NOT NULL);

COMMENT ON VIEW memory.refuted_lesson_evidence_v IS
    'The evidence of lessons whose correction the operator''s words refute now, without words that a person overruled for that evidence by bringing the lesson back. A lesson is taken out while all its evidence is in here.';
