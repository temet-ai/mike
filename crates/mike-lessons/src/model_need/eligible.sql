-- What sessions of each model did with and without a lesson in the 30 days before $1: one row per event, read
-- from tool calls, checks and corrections. What is not known gives no row, and is never a success.
-- basis:
--   withheld  the lesson did not reach the session: a draw kept it back, or the operator had to say it again.
--   sent      the same kind of draw sent it.
--   supplied  mike chose to send it, or a session that had it was corrected on it all the same.
--   earlier   the session had done it before the lesson first arrived. This can only ever show a success, so it
--             is support for the other three and never a rate.
-- Several events of one piece of work share a family and count once.
WITH RECURSIVE
-- Lessons mike wrote or a session saved, that are given for a prompt or step in one project. The revision here
-- is the lesson's own. The revision of a receipt or an outcome counts how often that was read again.
-- placement_covered_by names the document that says a lesson already, or only the nearest one it could go in.
-- What a session read in a hand-written document is not known, so a lesson that names one stays out. mike's own
-- rules file is recorded lesson by lesson for each session. A lesson that names it stays out only when it was
-- placed nowhere, which is how the file saying it already is stored. Keep the path the same as STANDING_FILE.
offered AS MATERIALIZED (
    SELECT l.id AS lesson_id, coalesce(p.merged_into_id, p.id) AS project_id, l.revision, l.text,
           regexp_replace(btrim(l.text), '\s+', ' ', 'g') AS words, k.code AS kind, src.code AS source,
           l.audience, l.audience_role, l.created_at, l.placement_covered_by AS named_file,
           l.session_id AS written_in,
           learned.session_id AS learned_in
      FROM memory.lessons l
      JOIN projects.projects p ON p.id = l.project_id
      JOIN memory.lesson_kinds k ON k.id = l.kind_id AND k.code IN ('correction', 'convention')
      JOIN memory.lesson_sources src ON src.id = l.source_id AND src.code NOT IN ('directive', 'worked_example')
      JOIN memory.lesson_stages st ON st.id = l.stage_id
      LEFT JOIN memory.lesson_routes r ON r.lesson_id = l.id
      LEFT JOIN memory.lesson_placements home ON home.id = l.placement_id
      LEFT JOIN memory.operator_turns learned ON learned.id = l.source_turn_id
     WHERE (st.code IN ('daily', 'long_term') OR (st.code = 'raw' AND src.code = 'operator'))
       AND l.archived_at IS NULL AND l.retired_at IS NULL
       AND (l.expires_at IS NULL OR l.expires_at > greatest($1::timestamptz, now()))
       AND coalesce(r.route, 'injection') = 'injection'
       AND (l.placement_covered_by IS NULL
            OR (l.placement_covered_by = '.claude/rules/mike-lessons.md' AND home.code <> 'nowhere'))
       AND coalesce(l.topic, '') NOT LIKE 'shared:%'
       AND coalesce(l.topic, '') NOT LIKE 'technique:%'
       AND NOT EXISTS (
           SELECT 1
             FROM memory.lesson_relations newer
             JOIN memory.lesson_relation_kinds rk ON rk.id = newer.kind_id AND rk.code = 'supersedes'
             JOIN memory.lesson_relation_statuses rs ON rs.id = newer.status_id AND rs.code = 'confirmed'
            WHERE newer.to_lesson_id = l.id)
)
,
-- A ban, or words about permission, secrets or loss, are no optional hint: such a lesson is never tried without.
-- Searching the text costs the most, so it is done last, only for the lessons the other tests leave.
eligible AS MATERIALIZED (
    SELECT *
      FROM offered l
     WHERE l.text !~* ('\m(never|must not|mustn.?t|do not|don.?t|should not|shouldn.?t|avoid|forbid(den)?'
                       || '|not allowed|permission\w*|permitted|approv\w*|authori[sz]\w*|consent'
                       || '|credentials?|secrets?|passwords?|destructive|irreversibl\w*|delet\w*'
                       || '|force.push\w*|ask (him|her|them|the operator|first|before))\M')
)
