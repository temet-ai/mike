-- #626 change A: validate the supplied_items checks the previous migration added NOT VALID.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.supplied_items VALIDATE CONSTRAINT supplied_items_kind_check;
ALTER TABLE memory.supplied_items VALIDATE CONSTRAINT supplied_items_topic_shape;
