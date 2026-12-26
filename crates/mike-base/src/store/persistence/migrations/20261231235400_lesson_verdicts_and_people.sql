-- A project review and the nightly retirement read the same verdicts, and both have to tell three things
-- apart: the advice was followed, the operator corrected what it says, and it did not fit the work. They
-- also have to know whether a person stands behind a lesson. The source 'operator' does not say that: it is
-- on every lesson saved with record_lesson, and a session's tool call is nobody's approval.
SET LOCAL lock_timeout = '5s';

-- Both withdrawal and restoration change the delivery snapshot without changing the wording.
CREATE OR REPLACE TRIGGER trg_lessons_row_changed_update
AFTER UPDATE ON memory.lessons
FOR EACH ROW WHEN (OLD.stage_id IS DISTINCT FROM NEW.stage_id
                   OR OLD.embedded_at IS DISTINCT FROM NEW.embedded_at
                   OR OLD.project_id IS DISTINCT FROM NEW.project_id
                   OR OLD.source_id IS DISTINCT FROM NEW.source_id
                   OR OLD.revision IS DISTINCT FROM NEW.revision
                   OR OLD.retired_at IS DISTINCT FROM NEW.retired_at)
EXECUTE FUNCTION mike.notify_row_changed_lessons();

CREATE OR REPLACE VIEW memory.lesson_verdicts AS
SELECT i.lesson_id, i.session_id, i.id AS supplied_item_id, v.judged_at, said.label,
       said.label IN ('used', 'came_back') AS followed,
       said.label IN ('corrected_anyway', 'came_back') AS corrected,
       v.hand_verdict IS NOT NULL AS by_hand,
       coalesce(i.chance, 1) < 1 AS let_through,
       btrim(i.item_text) = btrim(l.text) AS of_current_text,
       said.label = 'came_back' AND said.writer IN ('operator', 'claude', 'code')
           AND (v.hand_verdict IS NOT NULL OR btrim(v.evidence) <> '') AS disputes,
       v.evidence
  FROM memory.supplied_items i
  JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  JOIN memory.lessons l ON l.id = i.lesson_id
 CROSS JOIN LATERAL (
       SELECT coalesce(v.hand_verdict, v.verdict) AS label,
              decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL) AS writer) said
 WHERE i.item_kind = 'lesson' AND said.writer <> 'our_model';

COMMENT ON VIEW memory.lesson_verdicts IS
    'One row for each judged supply of a lesson, without the verdicts of mike''s own model. followed and corrected are independent: came_back is both, because the session followed the lesson and the operator corrected what it says; corrected_anyway is a lesson that was right and not followed. disputes: a came_back that a person checked, or that a dependable writer (Claude, or mike''s code) gave with the words it rests on. Those words are the judge''s own quote, so only by_hand is a person''s word. of_current_text is true only when the text that was supplied is the lesson''s text now, whatever its revision says. let_through: the lesson was sent as an experiment, against the selection.';

CREATE OR REPLACE VIEW memory.lessons_of_people (lesson_id, shown_by) AS
SELECT l.id, 'directive'
  FROM memory.lessons l
  JOIN memory.lesson_sources src ON src.id = l.source_id AND src.code = 'directive'
UNION ALL
SELECT l.id, 'approved'
  FROM config.change_log c
  JOIN memory.lessons l ON l.id::text = c.subject_key
 WHERE c.subject_kind = 'lesson_decision'
   AND c.new_value ->> 'stage' = 'daily'
   AND c.new_value ->> 'decided_by' = 'operator'
UNION ALL
SELECT l.id, 'said'
  FROM memory.lessons l
  JOIN memory.operator_turns t ON t.id = l.source_turn_id
 WHERE (t.opened_by IS NULL OR t.opened_by = 'operator')
   AND strpos(lower(t.user_prompt), lower(btrim(l.text))) > 0;

COMMENT ON VIEW memory.lessons_of_people IS
    'Lessons a person stands behind, and what shows it: directive (made from a directive the operator approved), approved (the operator approved the candidate) or said (the text stands word for word in the operator''s own prompt of its source turn). The lesson source ''operator'' is not in it: every lesson saved with record_lesson has that source, whoever wrote it. A lesson can have several rows. memory.lesson_authors follows the rewordings as well.';

CREATE OR REPLACE FUNCTION memory.lesson_authors(ids bigint[])
RETURNS TABLE (lesson_id bigint, author text) LANGUAGE sql STABLE AS $$
    WITH RECURSIVE line AS (
        SELECT l.id AS newest, l.id AS text_id FROM memory.lessons l WHERE l.id = ANY (ids)
        UNION
        SELECT line.newest, r.to_lesson_id
          FROM line
          JOIN memory.lesson_relations r ON r.from_lesson_id = line.text_id
          JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
          JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'rewritten'
          JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
    ), provenance AS (
        SELECT line.newest, bool_or(p.lesson_id IS NOT NULL) AS approved,
               bool_or(src.code = 'operator' AND l.session_id IS NULL AND l.source_turn_id IS NULL)
                   AS unknown
          FROM line
          JOIN memory.lessons l ON l.id = line.text_id
          JOIN memory.lesson_sources src ON src.id = l.source_id
          LEFT JOIN memory.lessons_of_people p ON p.lesson_id = line.text_id
         GROUP BY line.newest
    )
    SELECT newest,
           CASE WHEN approved THEN 'person'
                WHEN unknown THEN 'not_recorded'
                ELSE 'generated' END
      FROM provenance
$$;

COMMENT ON FUNCTION memory.lesson_authors(bigint[]) IS
    'Who stands behind each of these lessons: person (memory.lessons_of_people has it, or has a text that it was rewritten from), not_recorded (saved with record_lesson, and nothing says by which session) or generated. Only a generated lesson may be reworded, withdrawn or retired without being asked.';
