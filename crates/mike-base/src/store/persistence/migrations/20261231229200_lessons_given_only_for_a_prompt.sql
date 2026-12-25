-- #997: a project review can take a lesson out of the project's rules file, and a lesson that a
-- review reworded is given only for a prompt. A lesson's record then starts from the earlier texts of
-- its line. A lesson selection also counts the lessons whose situation has not come up, and those the
-- decision model gave no usable answer about.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.lesson_routes ADD COLUMN IF NOT EXISTS prompt_only_at timestamptz;

COMMENT ON COLUMN memory.lesson_routes.prompt_only_at IS
    'When a project review took the lesson out of the project''s rules file; NULL when none did. Such a lesson is given only for a prompt (memory.prompt_only_lessons).';

CREATE OR REPLACE VIEW memory.prompt_only_lessons (lesson_id, text_id) AS
WITH RECURSIVE reworded AS (
    SELECT r.from_lesson_id AS newer, r.to_lesson_id AS older
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
      JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'rewritten'
      JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
     WHERE r.decided_by = 'project_review'
), newest AS (
    SELECT newer AS lesson_id FROM reworded
    UNION
    SELECT lesson_id FROM memory.lesson_routes WHERE prompt_only_at IS NOT NULL
), line AS (
    SELECT n.lesson_id, n.lesson_id AS text_id
      FROM newest n
     WHERE NOT EXISTS (SELECT 1 FROM reworded later WHERE later.older = n.lesson_id)
    UNION
    SELECT line.lesson_id, r.older
      FROM line JOIN reworded r ON r.newer = line.text_id
)
SELECT lesson_id, text_id FROM line;

COMMENT ON VIEW memory.prompt_only_lessons IS
    'Lessons that are given only for a prompt, because a project review reworded them or took them out of the rules file: one row for each text of the lesson''s line, itself included. A text that a review replaced is a text_id of the newest lesson, never a lesson_id. A rewrite by the shape pass, which splits one lesson into several, is not followed. The record of such a lesson is the supplies of its texts on every route but standing.';

ALTER TABLE memory.lesson_supply_calls
    ADD COLUMN IF NOT EXISTS not_yet integer NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS no_answer integer NOT NULL DEFAULT 0;

ALTER TABLE memory.lesson_supply_calls DROP CONSTRAINT IF EXISTS lesson_supply_calls_reason_check;
ALTER TABLE memory.lesson_supply_calls ADD CONSTRAINT lesson_supply_calls_reason_check
    CHECK (reason IN (
        'supplied', 'off', 'state_unknown', 'no_candidates', 'own', 'held', 'topic_withheld',
        'jev_held_earlier', 'below_floor', 'situation_held', 'unlikely', 'over_budget', 'jev_held',
        'not_yet', 'no_answer'));

COMMENT ON COLUMN memory.lesson_supply_calls.not_yet IS
    'Lessons whose situation has not come up in this prompt, by the lesson_supply decision. They are asked about again at the next prompt.';
COMMENT ON COLUMN memory.lesson_supply_calls.no_answer IS
    'Lessons that open with a situation and were left out because no usable answer about it was there: no decision model, shadow mode, a failed call or an answer still on its way.';
