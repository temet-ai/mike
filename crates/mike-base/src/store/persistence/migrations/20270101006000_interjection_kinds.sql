SET LOCAL lock_timeout = '2s';

-- The kind of an interjection as it stands: what the model said first, unless the operator answered a
-- blind check about that message. The answer counts while its proof stands, so taking the proof back
-- brings the first kind back. Nothing is overwritten.
CREATE OR REPLACE VIEW memory.interjection_kinds_v AS
WITH said AS (
    SELECT DISTINCT ON (o.request_id, i.axis) o.request_id, i.axis, b.answer, b.proof
      FROM decisions.blind_checks b
      JOIN decisions.items i ON i.id = b.item_id
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
     WHERE o.point = 'correction_classifier'
       AND i.axis IN ('interjection_kind', 'corrects_prior_turn')
       AND o.request_id IS NOT NULL
       AND b.answer IS NOT NULL
       AND b.answer <> 'unsure'
       AND decisions.blind_proof_stands(b.proof)
     ORDER BY o.request_id, i.axis, b.answered_at DESC, b.id DESC
)
SELECT m.id, m.session_id, m.request_id, m.created_at, m.text,
       coalesce(k.answer, m.kind) AS kind,
       CASE WHEN k.answer IS NULL THEN m.probability ELSE 1 END::real AS probability,
       m.kind AS first_kind,
       CASE
           WHEN k.answer <> 'stage_correction' THEN k.proof
           WHEN k.answer IS NULL AND f.answer = 'false' THEN f.proof
       END AS refuted_by
  FROM memory.interjections m
  LEFT JOIN said k ON k.request_id = m.request_id AND k.axis = 'interjection_kind'
  LEFT JOIN said f ON f.request_id = m.request_id AND f.axis = 'corrects_prior_turn';

COMMENT ON VIEW memory.interjection_kinds_v IS
    'Each interjection with the kind in force. refuted_by names the operator''s words (check:<id>/turn:<id>) that say it did not correct how a stage works; NULL when nothing does.';

INSERT INTO memory.lesson_archived_reasons (code) VALUES ('correction_withdrawn')
ON CONFLICT (code) DO NOTHING;

CREATE TABLE IF NOT EXISTS memory.lesson_withdrawals (
    lesson_id    bigint      PRIMARY KEY REFERENCES memory.lessons(id) ON DELETE CASCADE,
    stage_id     bigint      NOT NULL REFERENCES memory.lesson_stages(id),
    proof        text        NOT NULL CHECK (proof ~ '^check:[0-9]+/turn:[0-9]{1,18}$'),
    withdrawn_at timestamptz NOT NULL DEFAULT now(),
    restored_at  timestamptz
);

COMMENT ON TABLE memory.lesson_withdrawals IS
    'Lessons taken out because the operator''s own words refuted every correction they were made from, with the stage they go back to. A lesson somebody brings back by hand stays: the same proof never takes it out twice.';
