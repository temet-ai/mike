-- #717: which cases a lesson fit in force learnt from, so that it goes out when one of them is withdrawn.
SET LOCAL lock_timeout = '2s';

CREATE TABLE memory.lesson_selection_evidence (
    fit_id    bigint  NOT NULL REFERENCES memory.lesson_selection_fits (id) ON DELETE CASCADE,
    item_id   bigint  NOT NULL,
    family_id bigint  NOT NULL,
    revision  integer NOT NULL,
    applied   boolean,
    used      boolean,
    PRIMARY KEY (fit_id, item_id),
    CONSTRAINT lesson_selection_evidence_says_something CHECK (applied IS NOT NULL OR used IS NOT NULL)
);

COMMENT ON TABLE memory.lesson_selection_evidence IS
    'One row per settled supply that an activated lesson fit was trained, cut or tested on, with what its receipt said then. A fit is taken back when one of them is gone, belongs to a session family that is now kept for evaluation, or says something else. item_id has no foreign key on purpose: a deleted supply must stay visible here.';
COMMENT ON COLUMN memory.lesson_selection_evidence.family_id IS
    'The oldest ancestor of the session, as decisions.learning_group names it.';

ALTER TABLE memory.lesson_selection_fits
    ADD COLUMN taken_back_by text,
    ADD CONSTRAINT lesson_selection_fits_taken_back_by_known
        CHECK (taken_back_by IN ('mike', 'operator')),
    ADD CONSTRAINT lesson_selection_fits_taken_back_by_someone
        CHECK ((taken_back_at IS NULL) = (taken_back_by IS NULL));

COMMENT ON COLUMN memory.lesson_selection_fits.taken_back_by IS
    'mike: a pass found that the fit harms or that its evidence was withdrawn. operator: a person took it out on the decisions page.';
