-- #711: every label of a decision says who wrote it, so that a decider learned from mike's records
-- is trained and scored without the labels Jev wrote.
SET LOCAL lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS decisions.label_writers (
    label_source text PRIMARY KEY,
    writer       text NOT NULL,
    whole_point  boolean NOT NULL DEFAULT true,
    CONSTRAINT label_writers_writer_check CHECK (writer = ANY (ARRAY[
        'operator', 'git', 'session', 'code', 'claude', 'jev', 'mixed']))
);

COMMENT ON TABLE decisions.label_writers IS
    'Who writes the labels of each label source: the operator, git, a later session''s behaviour, a rule in code, Claude, or Jev at another point. mixed: the source copies verdicts of several writers, and its SQL writes the writer on each row. A new source needs a row here and in docs/DECISION_LABELS.md.';

INSERT INTO decisions.label_writers (label_source, writer) VALUES
    ('operator_label', 'operator'),
    ('operator_kind', 'operator'),
    ('operator_gold_label', 'operator'),
    ('operator_gold_axes', 'operator'),
    ('operator_turn_mix', 'operator'),
    ('operator_proposal_decision', 'operator'),
    ('operator_relation_decision', 'operator'),
    ('operator_merge', 'operator'),
    ('placement_review', 'operator'),
    ('lesson_operator_verdict', 'operator'),
    ('hand_verdict', 'operator'),
    ('later_operator_turns', 'operator'),
    ('next_commit_author', 'git'),
    ('session_shipped', 'git'),
    ('operator_status_change', 'session'),
    ('thread_kept_moving', 'session'),
    ('asker_followed_up', 'session'),
    ('search_result_used', 'session'),
    ('search_used_reference', 'session'),
    ('woken_seat_acted', 'session'),
    ('next_task_state', 'session'),
    ('next_stop_facts', 'session'),
    ('next_gate_pass', 'session'),
    ('task_after_pass', 'session'),
    ('acceptance_verdict', 'session'),
    ('problem_after_24h', 'session'),
    ('steerer_nudge_reply', 'session'),
    ('message_anchor', 'code'),
    ('next_check_same_tree', 'code'),
    ('claude_review', 'claude'),
    ('sonnet_rejudge', 'claude'),
    ('second_answer', 'claude'),
    ('expected_trigger', 'claude'),
    ('steerer_llm_verdict', 'claude'),
    ('jev_after_stream', 'jev'),
    ('next_turn_reaction', 'mixed'),
    ('next_turn_reaction_after_note', 'mixed'),
    ('turn_guard_label', 'mixed'),
    ('precheck_decision', 'mixed'),
    ('sent_lesson_verdict', 'mixed'),
    ('held_lesson_verdict', 'mixed'),
    ('supplied_card_verdict', 'mixed'),
    ('recalled_lesson_verdict', 'mixed')
ON CONFLICT (label_source) DO UPDATE SET writer = EXCLUDED.writer;

UPDATE decisions.label_writers SET whole_point = false WHERE label_source = 'sonnet_rejudge';

COMMENT ON COLUMN decisions.label_writers.whole_point IS
    'False for a source that labels only some kind of call, so that it says nothing about the point as a whole: sonnet_rejudge labels the turns Jev was unsure about (#710). Such a label is left out of the point''s right-rate and label counts.';

CREATE TABLE IF NOT EXISTS decisions.retired_labels (
    point        text NOT NULL,
    label_source text NOT NULL,
    reason       text NOT NULL,
    PRIMARY KEY (point, label_source)
);

COMMENT ON TABLE decisions.retired_labels IS
    'Label sources that are left out when a point''s labels are read, and why. Their rows stay in decisions.outcomes.';

INSERT INTO decisions.retired_labels (point, label_source, reason) VALUES
    ('change_author', 'next_commit_author', 'scored below chance (#305)'),
    ('weasel_after', 'jev_after_stream', 'Jev labelled its own answer'),
    ('diagnostic_phrase', 'next_turn_reaction', 'scored below chance (#305)'),
    ('text_origin', 'next_turn_reaction', 'scored below chance (#305)'),
    ('directive', 'next_turn_reaction', 'scored below chance (#305)'),
    ('prod_detect', 'next_turn_reaction', 'scored below chance (#305)'),
    ('turn_judge', 'operator_label', 'scored below chance (#305); operator_gold_axes replaces it')
ON CONFLICT (point, label_source) DO UPDATE SET reason = EXCLUDED.reason;

CREATE OR REPLACE FUNCTION decisions.verdict_writer(model text, by_hand boolean)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN by_hand THEN 'operator'
        WHEN model LIKE 'typesafe/%' THEN 'jev'
        WHEN model LIKE 'claude%' THEN 'claude'
        WHEN model IN ('card_thread_call', 'recall_tag') THEN 'code'
        ELSE 'unknown'
    END
$$;

COMMENT ON FUNCTION decisions.verdict_writer(text, boolean) IS
    'Who wrote a supply verdict: the operator by hand, else the model on the row. card_thread_call and recall_tag are verdicts that mike''s code gave from what the session did.';

CREATE OR REPLACE FUNCTION decisions.one_writer(writers text[])
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN 'jev' = ANY (writers) THEN 'jev'
        WHEN 'unknown' = ANY (writers) OR cardinality(writers) = 0 THEN 'unknown'
        WHEN 'claude' = ANY (writers) THEN 'claude'
        WHEN 'code' = ANY (writers) THEN 'code'
        ELSE writers[1]
    END
$$;

COMMENT ON FUNCTION decisions.one_writer(text[]) IS
    'The writer of a label drawn from several verdicts: jev as soon as one of them is Jev''s.';

ALTER TABLE decisions.outcomes ADD COLUMN IF NOT EXISTS writer text;

UPDATE decisions.outcomes o
   SET writer = coalesce(w.writer, 'unknown')
  FROM decisions.outcomes x
  LEFT JOIN decisions.label_writers w ON w.label_source = x.label_source
 WHERE x.id = o.id AND o.writer IS NULL;

CREATE OR REPLACE FUNCTION decisions.fill_label_writer()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.writer IS NULL THEN
        SELECT w.writer INTO NEW.writer
          FROM decisions.label_writers w WHERE w.label_source = NEW.label_source;
        NEW.writer := coalesce(NEW.writer, 'unknown');
    END IF;
    RETURN NEW;
END $$;

DROP TRIGGER IF EXISTS trg_outcomes_label_writer ON decisions.outcomes;
CREATE TRIGGER trg_outcomes_label_writer
BEFORE INSERT ON decisions.outcomes
FOR EACH ROW EXECUTE FUNCTION decisions.fill_label_writer();

ALTER TABLE decisions.outcomes ALTER COLUMN writer SET NOT NULL;
ALTER TABLE decisions.outcomes DROP CONSTRAINT IF EXISTS outcomes_writer_check;
ALTER TABLE decisions.outcomes ADD CONSTRAINT outcomes_writer_check CHECK (writer = ANY (ARRAY[
    'operator', 'git', 'session', 'code', 'claude', 'jev', 'mixed', 'unknown']));

COMMENT ON COLUMN decisions.outcomes.writer IS
    'Who wrote the label. An insert that leaves it out gets the writer of its label_source from decisions.label_writers. mixed: a row written before this column from verdicts of several writers. unknown: the source has no writer.';

CREATE INDEX IF NOT EXISTS idx_decision_outcomes_labelled_at ON decisions.outcomes (labelled_at);

CREATE OR REPLACE VIEW decisions.labels AS
SELECT o.record_id, r.point, r.created_at AS decided_at, o.label = 'right' AS is_right,
       o.label_source, o.writer,
       o.writer NOT IN ('jev', 'mixed', 'unknown') AS not_by_jev,
       coalesce(w.whole_point, true) AS whole_point,
       CASE o.writer
           WHEN 'operator' THEN 0
           WHEN 'git' THEN 1 WHEN 'session' THEN 1 WHEN 'code' THEN 1
           WHEN 'claude' THEN 2
           WHEN 'jev' THEN 4
           ELSE 3
       END AS writer_rank,
       o.labelled_at
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id
  LEFT JOIN decisions.label_writers w ON w.label_source = o.label_source
 WHERE NOT EXISTS (SELECT 1 FROM decisions.retired_labels gone
                    WHERE gone.point = r.point AND gone.label_source = o.label_source);

COMMENT ON VIEW decisions.labels IS
    'The labels of every decision point, without the retired sources. A point''s labels that Jev did not write: WHERE point = ... AND not_by_jev. Where one label per decision is wanted, take the lowest writer_rank, then the newest: the operator''s own label counts before any other, whenever it was written. whole_point is false for a source that labels only some kind of call.';
