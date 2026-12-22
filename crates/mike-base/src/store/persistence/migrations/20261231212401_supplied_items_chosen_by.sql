-- #705: every lesson supply says which rule chose it.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.supplied_items
    ADD COLUMN IF NOT EXISTS chosen_by text
        CONSTRAINT supplied_items_chosen_by_check CHECK (chosen_by IN ('situation', 'text')),
    ADD COLUMN IF NOT EXISTS situation_score double precision;

COMMENT ON COLUMN memory.supplied_items.chosen_by IS
    'Lessons mike chose: situation when the lesson had enough judged supplies to be ranked by the session''s state, text when it was ranked by its match with the prompt. NULL on cards, topics, standing lessons and rows older than the column.';
COMMENT ON COLUMN memory.supplied_items.situation_score IS
    'The score that ranked a lesson chosen by situation: cosine of the session''s state with the lesson''s used mean minus cosine with its not-used mean, or the first alone when it has no not-used supply. NULL when chosen_by is not situation.';
