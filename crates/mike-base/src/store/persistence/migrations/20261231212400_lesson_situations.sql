-- #705: a lesson with history is chosen by how near the session's state is to the states it was used
-- in and to the states it was not. One row per lesson and embedding model, rebuilt by the
-- supply-verdict worker from the stored turn_prompt vectors.
CREATE TABLE IF NOT EXISTS memory.lesson_situations (
    lesson_id       bigint      NOT NULL REFERENCES memory.lessons(id) ON DELETE CASCADE,
    embedding_model text        NOT NULL,
    used_mean       vector(768),
    used_n          integer     NOT NULL,
    not_used_mean   vector(768),
    not_used_n      integer     NOT NULL,
    refreshed_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (lesson_id, embedding_model),
    CONSTRAINT lesson_situations_used_mean_with_count
        CHECK (used_n >= 0 AND (used_mean IS NULL) = (used_n = 0)),
    CONSTRAINT lesson_situations_not_used_mean_with_count
        CHECK (not_used_n >= 0 AND (not_used_mean IS NULL) = (not_used_n = 0))
);

COMMENT ON TABLE memory.lesson_situations IS
    'Per lesson and embedding model: the mean session state of its supplies judged used, and of its supplies judged ignored or not_applicable. A state is the mean of the supply turn''s turn_prompt vector and the three before it in the session. A supply whose turn has no vector is not counted. Rebuilt by the supply_verdict worker after verdicts land and at least daily; read by lesson relevance selection.';
COMMENT ON COLUMN memory.lesson_situations.used_n IS
    'Supplies behind used_mean. A row with both counts 0 says the lesson was judged and no supply turn has a vector on this model.';
COMMENT ON COLUMN memory.lesson_situations.not_used_n IS
    'Supplies behind not_used_mean: verdict ignored or not_applicable. corrected_anyway and came_back are in neither mean.';
