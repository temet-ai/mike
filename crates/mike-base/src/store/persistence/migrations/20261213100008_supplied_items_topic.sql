-- #626 change A: a recall topic a request carried is a supplied item too. A topic row names its
-- topic and nothing else; the lesson and card shape checks already hold for it. The kind check is
-- widened by dropping and re-adding it NOT VALID; the next migration validates both.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.supplied_items ADD COLUMN IF NOT EXISTS topic text;

ALTER TABLE memory.supplied_items DROP CONSTRAINT IF EXISTS supplied_items_kind_check;
ALTER TABLE memory.supplied_items ADD CONSTRAINT supplied_items_kind_check
    CHECK (item_kind IN ('lesson', 'card', 'topic')) NOT VALID;

ALTER TABLE memory.supplied_items DROP CONSTRAINT IF EXISTS supplied_items_topic_shape;
ALTER TABLE memory.supplied_items ADD CONSTRAINT supplied_items_topic_shape
    CHECK ((item_kind = 'topic') = (topic IS NOT NULL)) NOT VALID;
