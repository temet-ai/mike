-- #736: every lesson supply records what the floor saw.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.supplied_items
    ADD COLUMN IF NOT EXISTS use_probability double precision,
    ADD COLUMN IF NOT EXISTS fan integer,
    ADD COLUMN IF NOT EXISTS matched_by_words boolean,
    ADD COLUMN IF NOT EXISTS calibration_id bigint
        REFERENCES memory.lesson_use_calibrations(id) ON DELETE SET NULL;

COMMENT ON COLUMN memory.supplied_items.use_probability IS
    'Lessons mike chose: the probability of use that let it over the floor. NULL on cards, topics, standing lessons, rows older than the column, and a lesson mike chose before it.';
COMMENT ON COLUMN memory.supplied_items.fan IS
    'How many candidates of the same request were over the text cut, this one included. NULL where use_probability is.';
COMMENT ON COLUMN memory.supplied_items.matched_by_words IS
    'Whether the score came from shared words alone, because the request or the lesson had no vector yet. Such a score is on a lower scale. NULL where use_probability is.';
COMMENT ON COLUMN memory.supplied_items.calibration_id IS
    'The calibration behind use_probability. NULL with a use_probability set says the weights built into mike.';
