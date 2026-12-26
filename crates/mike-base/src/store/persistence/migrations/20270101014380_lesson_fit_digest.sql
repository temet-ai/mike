-- #717: a damaged model in memory.lesson_selection_fits made every read of the table fail, so no fit was in
-- force, none could be made, and the row stayed. A stored model now has the digest it was written with. One
-- that does not match it, or that cannot be used, is passed over for the newest sound one before it, and the
-- next pass takes it back.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_selection_fits ADD COLUMN model_digest text;

UPDATE memory.lesson_selection_fits
   SET model_digest = decisions.learning_text_digest(model::text)
 WHERE model IS NOT NULL;

ALTER TABLE memory.lesson_selection_fits
    ADD CONSTRAINT lesson_selection_fits_digest_with_its_model
        CHECK ((model IS NULL) = (model_digest IS NULL));

COMMENT ON COLUMN memory.lesson_selection_fits.model_digest IS
    'SHA-256 of model as text, set when the row is inserted and never again. A model that no longer matches it was changed since, and is not used.';

CREATE FUNCTION memory.digest_lesson_fit()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.model_digest := decisions.learning_text_digest(NEW.model::text);
    RETURN NEW;
END $$;

COMMENT ON FUNCTION memory.digest_lesson_fit() IS
    'Sets memory.lesson_selection_fits.model_digest for a new row, so that no writer can leave it out.';

CREATE TRIGGER trg_lesson_fit_digest BEFORE INSERT ON memory.lesson_selection_fits
    FOR EACH ROW EXECUTE FUNCTION memory.digest_lesson_fit();
