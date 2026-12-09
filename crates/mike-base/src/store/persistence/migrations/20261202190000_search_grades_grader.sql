-- The overnight grader now scores each of a search's first ten results from the result's own
-- text, found by reference, instead of only the results its re-run of the search finds again.
-- grader names the grader that wrote the row; the worker grades again every event whose row
-- an older grader wrote, so the rows written before this change are graded again.

ALTER TABLE memory.search_grades
    ADD COLUMN grader smallint NOT NULL DEFAULT 1;

COMMENT ON COLUMN memory.search_grades.grader IS 'Version of the overnight grader that wrote the row. 1: first_ten results were scored only when the grader''s re-run of the search found them again. 2: each first_ten result is scored from its own text (the re-run''s document, else its stored passage by reference, else the text the search showed). The worker grades again any event whose row has a lower version than its own.';
