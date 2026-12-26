-- #719: a label from the review page is a review, and not the operator's word.
--
-- Anything that can reach mike's API can set a label on that page, and no row says who did. Such a label
-- still decides what mike shows for a turn, over the judge's verdict. It only stops being called the
-- operator's: the turn and the ledger entry say review.
--
-- operator is kept for what can be proven: his answer to a blind check, for as long as its proof stands.
-- That answer wins over a review label, also over a later one.
--
-- No label is deleted or changed, and none is given to another author. Each old value goes over to exactly
-- one new one. The ledger entries are listed in memory.ask_kind_rewrites, and memory.restore_ask_kinds()
-- gives them back.
SET LOCAL lock_timeout = '2s';

CREATE VIEW eval.turn_labels_in_force_v AS
SELECT DISTINCT ON (x.turn_id, x.axis) x.turn_id, x.axis, x.label, x.is_proven, x.set_at
  FROM (
    SELECT l.subject_id AS turn_id, l.axis, l.label, false AS is_proven, l.created_at AS set_at, l.id
      FROM eval.labels_as_of('infinity'::timestamptz) l
     WHERE l.subject_kind = 'turn'
       AND l.tier = 'gold'
       AND l.axis IN ('reaction', 'delivery')
    UNION ALL
    SELECT coalesce(i.operator_turn_id, o.operator_turn_id), i.axis, b.answer, true, b.answered_at, b.id
      FROM decisions.blind_checks b
      JOIN decisions.items i ON i.id = b.item_id AND i.axis IN ('reaction', 'delivery')
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = 'turn_judge'
     WHERE b.answer <> 'unsure'
       AND decisions.blind_proof_stands(b.proof)
       AND (i.axis <> 'reaction'
            OR NOT EXISTS (
                SELECT 1
                  FROM memory.reply_links k
                 WHERE k.changed_at > b.answered_at
                   AND coalesce(i.operator_turn_id, o.operator_turn_id)
                       IN (k.later_turn_id, k.earlier_turn_id)))
  ) x
 WHERE x.turn_id IS NOT NULL
 ORDER BY x.turn_id, x.axis, x.is_proven DESC, x.set_at DESC, x.id DESC;

COMMENT ON VIEW eval.turn_labels_in_force_v IS
'The label that counts for each turn and axis, over the judge''s verdict. is_proven is true only for the operator''s answer to a blind check whose proof stands; it wins over any label of the review page. An answer on the reaction no longer counts once the link between the turn and its reply has changed since.';

ALTER TABLE memory.operator_turns
    DROP CONSTRAINT operator_turns_outcome_source_check,
    ADD CONSTRAINT operator_turns_outcome_source_check CHECK (
        outcome_source IN ('judge', 'review', 'operator', 'frustration_close', 'no_verdict'));

ALTER TABLE memory.ask_ledger_entries
    DROP CONSTRAINT ask_ledger_entries_kind_source_check,
    ADD CONSTRAINT ask_ledger_entries_kind_source_check CHECK (
        kind_source IN ('keyword', 'judge', 'review', 'operator'));

ALTER TABLE memory.ask_kind_rewrites
    DROP CONSTRAINT ask_kind_rewrites_reason_check,
    ADD CONSTRAINT ask_kind_rewrites_reason_check CHECK (
        reason IN ('sent_by_a_program', 'set_on_the_review_page'));

UPDATE memory.operator_turns t
   SET outcome_source = 'review'
 WHERE t.outcome_source = 'operator'
   AND NOT EXISTS (SELECT 1 FROM eval.turn_labels_in_force_v g WHERE g.turn_id = t.id AND g.is_proven);

WITH due AS MATERIALIZED (
    SELECT a.id, a.kind, a.kind_source, a.kind_updated_at
      FROM memory.ask_ledger_entries a
     WHERE a.kind_source = 'operator'
       AND NOT EXISTS (
           SELECT 1
             FROM memory.turn_facts f
             JOIN eval.turn_labels_in_force_v g ON g.turn_id = f.operator_turn_id
                                               AND g.axis = 'reaction' AND g.is_proven
            WHERE f.session_id = a.session_id
              AND f.next_genuine_request_id = a.request_id)
       FOR UPDATE OF a
), kept AS (
    INSERT INTO memory.ask_kind_rewrites
           (entry_id, reason, was_kind, was_kind_source, was_updated_at,
            became_kind, became_kind_source, became_updated_at)
    SELECT d.id, 'set_on_the_review_page', d.kind, d.kind_source, d.kind_updated_at,
           d.kind, 'review', d.kind_updated_at
      FROM due d
    RETURNING entry_id, became_kind_source
)
UPDATE memory.ask_ledger_entries a
   SET kind_source = k.became_kind_source
  FROM kept k
 WHERE a.id = k.entry_id;

COMMENT ON COLUMN memory.operator_turns.outcome_source IS
'Where the outcome comes from. judge: the live verdict. review: a label set on the review page; nobody can show who set it. operator: the operator''s answer to a blind check, with its proof. frustration_close: the session was closed in frustration on this turn. no_verdict: nothing counts.';
COMMENT ON COLUMN memory.ask_ledger_entries.kind_source IS
'Who set the kind. keyword: the words of the message. judge: the classifier or the verdict on the turn before. review: a label of the review page on that turn. operator: the operator''s answer to a blind check on that turn, with its proof.';
