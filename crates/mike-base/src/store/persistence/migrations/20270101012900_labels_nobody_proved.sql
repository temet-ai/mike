-- #718: a label counts as the operator's only when it can be shown that he gave it.
--
-- Ten label sources were called the operator's because of the page or the call they came through. Anything
-- that can reach mike's API can click there, and no row says who did. Every label clicked on the review
-- page so far was clicked on three days, none of them with the suggestion hidden.
--
--   Labels from those clicks, or copied from them. Retired, and no longer written:
--     turn_judge             operator_gold_axes
--     label_prelabel         operator_gold_label
--     session_judge          operator_turn_mix    the clicked reactions of the session's turns
--     correction_classifier  operator_kind        the clicked reaction, copied to the message after the turn
--
--   Something that did happen, by a hand nobody recorded. Still written, and in no rate:
--     operator_proposal_decision, operator_relation_decision, placement_review, operator_merge,
--     lesson_operator_verdict (its other label comes from silence), hand_verdict
--
-- No row is deleted and no answer changes. A row that claimed the operator now says that its writer is
-- unknown, and keeps the claim in its evidence.
SET LOCAL lock_timeout = '2s';

UPDATE decisions.label_writers
   SET writer = 'unknown'
 WHERE writer = 'operator';

UPDATE decisions.label_writers
   SET whole_point = false
 WHERE label_source IN ('operator_proposal_decision', 'operator_relation_decision', 'hand_verdict');

INSERT INTO decisions.retired_labels (point, label_source, reason) VALUES
    ('turn_judge', 'operator_gold_axes',
     'read from labels clicked on the review page; nothing shows that the operator clicked them'),
    ('label_prelabel', 'operator_gold_label',
     'read from labels clicked on the review page; nothing shows that the operator clicked them'),
    ('session_judge', 'operator_turn_mix',
     'counts the reactions clicked on the review page; nothing shows that the operator clicked them'),
    ('correction_classifier', 'operator_kind',
     'a copy of the reaction clicked for the turn before; nothing shows that the operator clicked it')
ON CONFLICT (point, label_source) DO UPDATE SET reason = EXCLUDED.reason;

UPDATE decisions.outcomes o
   SET writer = 'unknown',
       evidence = o.evidence || jsonb_build_object('claimed_writer', o.writer)
  FROM decisions.label_writers w
 WHERE w.label_source = o.label_source
   AND w.writer = 'unknown'
   AND o.writer = 'operator';

COMMENT ON COLUMN decisions.label_writers.writer IS
    'operator only where every row can show that the operator gave the label, such as his own typed words. A page or a call that anybody can use proves nothing: such a source is unknown.';
COMMENT ON COLUMN decisions.outcomes.writer IS
    'Who wrote the label. An insert that leaves it out gets the writer of its label_source from decisions.label_writers. mixed: a row written before this column from verdicts of several writers. unknown: nobody can show who wrote it; it counts in no rate. A row that was called the operator''s without proof keeps that in evidence.claimed_writer.';
