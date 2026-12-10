-- #465: a card whose checkpoint is more than a day old is supplied as its stale variant: the same
-- card without "Where we are" and "Next up", with a line naming the checkpoint date and asking the
-- session to read the thread and checkpoint before acting on it. The card header now names the
-- checkpoint date too, so every card is rebuilt once: source_max_at is reset to make each card
-- older than its sources, and the card worker's next pass renders both texts.

ALTER TABLE work.thread_cards ADD COLUMN IF NOT EXISTS stale_text text;

ALTER TABLE work.thread_cards DROP CONSTRAINT IF EXISTS thread_cards_stale_text_bounded;
ALTER TABLE work.thread_cards
    ADD CONSTRAINT thread_cards_stale_text_bounded CHECK (octet_length(stale_text) <= 1500);

COMMENT ON COLUMN work.thread_cards.stale_text IS
    'The card as supplied once its checkpoint is more than a day old: no Where we are or Next up, and a line naming the checkpoint date. NULL until the card worker rebuilds the card.';

DROP TRIGGER IF EXISTS trg_thread_cards_change_generation_upd ON work.thread_cards;
CREATE TRIGGER trg_thread_cards_change_generation_upd
    AFTER UPDATE ON work.thread_cards
    FOR EACH ROW
    WHEN ((OLD.card, OLD.text, OLD.content_hash, OLD.refs, OLD.stale_text)
          IS DISTINCT FROM (NEW.card, NEW.text, NEW.content_hash, NEW.refs, NEW.stale_text))
    EXECUTE FUNCTION memory.bump_change_generation('thread_cards');

UPDATE work.thread_cards SET source_max_at = '-infinity';
