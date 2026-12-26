-- #718: which delivered thread card a decision sent, proven by the text and never by how close the two
-- are in time. The hash of a card is that of its text. Several decisions of one session can send the same
-- text, so a delivery is a decision's only when no other had sent that text by the time it arrived. A
-- decision is written down before its card goes out, so a later one cannot have sent it. Where two could
-- have, neither gets the card.
SET LOCAL lock_timeout = '10s';

CREATE VIEW memory.sent_cards AS
SELECT k.id AS keeper_supply_id, k.session_uuid, k.thread_id, k.block_hash, k.signals,
       k.created_at AS sent_at, arrived.id AS supplied_item_id, arrived.supplied_at
  FROM memory.keeper_supplies k
  JOIN sessions.sessions s ON s.session_uuid = k.session_uuid
 CROSS JOIN LATERAL (
       SELECT i.id, i.supplied_at
         FROM memory.supplied_items i
        WHERE i.session_id = s.id AND i.item_kind = 'card' AND i.card_hash = k.block_hash
        ORDER BY i.supplied_at, i.id
        LIMIT 1) arrived
 WHERE k.arm = 'keeper'
   AND k.block_hash IS NOT NULL
   AND k.created_at <= arrived.supplied_at
   AND NOT EXISTS (
       SELECT 1 FROM memory.keeper_supplies other
        WHERE other.session_uuid = k.session_uuid AND other.block_hash = k.block_hash
          AND other.id <> k.id AND other.created_at <= arrived.supplied_at);

COMMENT ON VIEW memory.sent_cards IS
    'The first delivery of each thread card text in a session, with the one decision that is known to have sent it. No row: it never arrived, or two decisions had sent the same text by then and nobody can tell whose it was.';

-- supplied_card_verdict took any card of the thread within eleven minutes and could give one card to two
-- decisions. It also labelled from a small model's verdict, and kept that label when a stronger model
-- judged the card again. The old rows stay as history.
INSERT INTO decisions.label_writers (label_source, writer, whole_point)
VALUES ('sent_card_verdict', 'mixed', true)
ON CONFLICT (label_source) DO NOTHING;

INSERT INTO decisions.retired_labels (point, label_source, reason) VALUES
    ('thread_pick', 'supplied_card_verdict',
     'matched by session, thread and eleven minutes, and labelled from verdicts that were given again later; sent_card_verdict has the card that the decision is proven to have sent, once its verdict is final')
ON CONFLICT (point, label_source) DO UPDATE SET reason = EXCLUDED.reason;
