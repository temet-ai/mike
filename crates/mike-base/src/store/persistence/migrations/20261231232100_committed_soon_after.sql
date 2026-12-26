-- #1067: a commit within 15 minutes of a change names who made it, without a model. The label is given
-- only to an answer that named a session, so it says nothing about the point as a whole.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.label_writers (label_source, writer, whole_point)
VALUES ('committed_soon_after', 'git', false)
ON CONFLICT (label_source) DO UPDATE
   SET writer = EXCLUDED.writer, whole_point = EXCLUDED.whole_point;
