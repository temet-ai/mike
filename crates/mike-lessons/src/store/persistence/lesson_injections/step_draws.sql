-- Enters held lessons into the draw at a tool step and returns those that got in. Only a lesson that is
-- returned may go out: a lesson that any draw had in this context before, sent or kept back, is not drawn again.
-- Two requests at once cannot both get it in. One that was reworded since it was asked about does not get in.
INSERT INTO decisions.lesson_draws
       (attempt_id, lesson_id, session_id, lesson_revision, context_id, stage, chance, drawn)
SELECT d.attempt_id, d.lesson_id, d.session_id, d.lesson_revision, d.context_id, 'step', d.chance, d.drawn
  FROM jsonb_to_recordset($1) AS d(
       attempt_id uuid, lesson_id bigint, session_id bigint, lesson_revision integer,
       context_id bigint, chance double precision, drawn boolean)
  JOIN memory.lessons l ON l.id = d.lesson_id AND l.revision = d.lesson_revision
 WHERE NOT EXISTS (
       SELECT 1 FROM decisions.lesson_draws earlier
        WHERE earlier.session_id = d.session_id AND earlier.context_id = d.context_id
          AND earlier.lesson_id = d.lesson_id)
    ON CONFLICT DO NOTHING
RETURNING lesson_id
