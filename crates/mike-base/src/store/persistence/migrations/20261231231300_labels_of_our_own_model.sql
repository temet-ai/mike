-- #1075: since 26 December 2026 mike's own model writes the supply verdicts. A label drawn from one of
-- its verdicts has the writer our_model, and no right-rate counts it: the model would be right because
-- it said so itself.
SET LOCAL lock_timeout = '5s';

-- The view goes first and then outcomes, the order in which the running mikes take the locks.
CREATE OR REPLACE VIEW decisions.labels AS
SELECT o.record_id, r.point, r.created_at AS decided_at, o.label = 'right' AS is_right,
       o.label_source, o.writer,
       o.writer NOT IN ('jev', 'our_model', 'mixed', 'unknown') AS not_by_jev,
       coalesce(w.whole_point, true) AS whole_point,
       CASE o.writer
           WHEN 'operator' THEN 0
           WHEN 'git' THEN 1 WHEN 'session' THEN 1 WHEN 'code' THEN 1
           WHEN 'claude' THEN 2
           WHEN 'jev' THEN 4
           WHEN 'silence' THEN 5
           WHEN 'our_model' THEN 6
           ELSE 3
       END AS writer_rank,
       o.labelled_at
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id
  LEFT JOIN decisions.label_writers w ON w.label_source = o.label_source
 WHERE NOT EXISTS (SELECT 1 FROM decisions.retired_labels gone
                    WHERE gone.point = r.point AND gone.label_source = o.label_source);

COMMENT ON VIEW decisions.labels IS
    'The labels of every decision point, without the retired sources. A point''s labels that count as proof: WHERE point = ... AND not_by_jev AND whole_point. not_by_jev is true for the operator, git, sessions, code, Claude and silence; it is false for a label by Jev or by mike''s own model (our_model), and for one whose writer is not known. Where one label per decision is wanted, take the lowest writer_rank, then the newest: the operator''s own label counts before any other, whenever it was written, and our_model after all. whole_point is false for a source that can only say right, can only say wrong, or labels only calls that are harder or easier than the rest.';

ALTER TABLE decisions.outcomes DROP CONSTRAINT IF EXISTS outcomes_writer_check;
ALTER TABLE decisions.outcomes ADD CONSTRAINT outcomes_writer_check CHECK (writer = ANY (ARRAY[
    'operator', 'git', 'session', 'code', 'claude', 'jev', 'our_model', 'silence', 'mixed', 'unknown']));

CREATE OR REPLACE FUNCTION decisions.verdict_writer(model text, by_hand boolean)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN by_hand THEN 'operator'
        WHEN model LIKE 'typesafe/%' THEN 'jev'
        WHEN model LIKE 'local/%' THEN 'our_model'
        WHEN model LIKE 'claude%' THEN 'claude'
        WHEN model IN ('card_thread_call', 'recall_tag') THEN 'code'
        ELSE 'unknown'
    END
$$;

COMMENT ON FUNCTION decisions.verdict_writer(text, boolean) IS
    'Who wrote a supply verdict: the operator by hand, else the model on the row. local/... is mike''s own model. card_thread_call and recall_tag are verdicts that mike''s code gave from what the session did.';

CREATE OR REPLACE FUNCTION decisions.one_writer(writers text[])
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN 'our_model' = ANY (writers) THEN 'our_model'
        WHEN 'jev' = ANY (writers) THEN 'jev'
        WHEN 'unknown' = ANY (writers) OR cardinality(writers) = 0 THEN 'unknown'
        WHEN 'claude' = ANY (writers) THEN 'claude'
        WHEN 'code' = ANY (writers) THEN 'code'
        ELSE writers[1]
    END
$$;

COMMENT ON FUNCTION decisions.one_writer(text[]) IS
    'The writer of a label drawn from several verdicts: our_model as soon as one of them is by mike''s own model, else jev as soon as one is Jev''s.';

-- Until now a verdict by mike's own model gave its label the writer unknown, and no verdict by
-- another model did.
UPDATE decisions.outcomes SET writer = 'our_model'
 WHERE writer = 'unknown'
   AND label_source IN ('sent_lesson_verdict', 'held_lesson_verdict', 'supplied_card_verdict',
                        'recalled_lesson_verdict');

COMMENT ON COLUMN decisions.outcomes.writer IS
    'Who wrote the label. An insert that leaves it out gets silence when the label is its source''s silent_label in decisions.label_writers, else the writer named there. our_model: drawn from a verdict of mike''s own decision model; no right-rate counts it. silence: nobody did anything in the time the source waits. mixed: verdicts of several writers, or a lesson that mike''s own lesson check retired. unknown: the source has no writer.';
