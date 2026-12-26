-- #719: the local model can decide whether a turn was corrected. The verdict says which model did,
-- and a move of a decision from one answerer to another is kept with the figures it rests on (#716).
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.turn_verdicts ADD COLUMN IF NOT EXISTS corrected_by text;

COMMENT ON COLUMN memory.turn_verdicts.corrected_by IS
    'The model that decided whether the turn was corrected, which is the first thing the reaction rests on. It can differ from model, which gave the rest of the verdict. NULL when nothing had to be decided (no next message), on verdicts of the older single-label shape, and on rows from before this column.';

CREATE TABLE IF NOT EXISTS decisions.moves (
    id              bigint           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    point           text             NOT NULL CHECK (btrim(point) <> ''),
    part            text             NOT NULL CHECK (btrim(part) <> ''),
    from_answerer   text             NOT NULL CHECK (btrim(from_answerer) <> ''),
    to_answerer     text             NOT NULL CHECK (btrim(to_answerer) <> ''),
    labels          integer          CHECK (labels > 0),
    from_right      integer          CHECK (from_right BETWEEN 0 AND labels),
    to_right        integer          CHECK (to_right BETWEEN 0 AND labels),
    difference_low  double precision CHECK (difference_low BETWEEN -1 AND 1),
    difference_high double precision CHECK (difference_high BETWEEN difference_low AND 1),
    source          text             NOT NULL CHECK (btrim(source) <> ''),
    moved_at        timestamptz      NOT NULL DEFAULT now(),
    CONSTRAINT moves_figures_together CHECK (
        num_nulls(labels, from_right, to_right, difference_low, difference_high) IN (0, 5))
);

COMMENT ON TABLE decisions.moves IS
    'Each time a part of a decision point was handed from one answerer to another, with the comparison it rests on. A row is a record of the move: the settings say who answers now, and config.change_log holds every change of them.';
COMMENT ON COLUMN decisions.moves.part IS
    'Which of the point''s answers moved, such as "corrected" at turn_judge.';
COMMENT ON COLUMN decisions.moves.labels IS
    'How many labelled decisions the two answerers were compared on. The figures are all given or all NULL.';
COMMENT ON COLUMN decisions.moves.difference_low IS
    'The lower end of the 95% interval of the share the new answerer had right minus the share the old one had right. difference_high is the upper end.';
COMMENT ON COLUMN decisions.moves.source IS
    'Where the comparison is written up, or why the decision was moved.';

COMMENT ON TABLE decisions.local_answers IS
    'What a model on one of the operator''s own machines answered to a yes/no question about a decision that was also put to Jev, from the same stored facts. The verdict takes the answer while local_answers.decides is on and it came in time (composed -> ''live'' of the decision record says so); every other answer is only compared with Jev''s. One row per decision, question and model, with either an answer or the error that says why there is none.';
