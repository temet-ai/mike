-- #718: a lesson that mike would send can be drawn to stay back, once the model that is about to read it has
-- shown that it does this without being told. Without a draw nobody would see whether that still holds.
--
-- The other stages draw a held lesson to go out. This one draws a chosen lesson to stay back, so there is no
-- hold that could have been right or wrong, and no figure about holds may count it. drawn and chance mean the
-- same in every stage: that the lesson went out, and how likely that was.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.lesson_draws
    DROP CONSTRAINT lesson_draws_stage_check,
    ADD CONSTRAINT lesson_draws_stage_check
        CHECK (stage IN ('model', 'learned', 'match', 'step', 'model_need', 'legacy')),
    ADD CONSTRAINT lesson_draws_model_need_in_a_context
        CHECK (stage <> 'model_need' OR (context_id IS NOT NULL AND lesson_revision IS NOT NULL));

COMMENT ON TABLE decisions.lesson_draws IS
    'One row per lesson that a draw decided about: a held one that could go out anyway, or, in stage model_need, a chosen one that could stay back. drawn: it was to go out. chance: how likely that was. attempt_id is the decision that the draw belongs to. The supply it became is the memory.supplied_items row with that decision_attempt, lesson and chance, and nothing else links the two. legacy: drawn before supplies carried the attempt, so what came of it is not known.';

COMMENT ON COLUMN decisions.lesson_draws.stage IS
    'Where the lesson was held. At a prompt: model, learned (the fitted selection) or match (the match floor). step: after a tool step, by the model, with dice of its own and at most once per session, context and lesson. legacy: drawn before supplies carried the attempt. model_need was not held: the lesson was chosen, and drawn to go out or stay back because the model reading it had done the same without it.';

COMMENT ON VIEW decisions.let_through_lessons IS
    'The lessons that a draw sent, with what came of each. supplied_item_id is NULL when it never reached a request, and for every legacy draw. Holding one was right when the session did not use it. That says nothing in stage model_need, where the lesson was chosen and not held: leave that stage out of any rate of holds. verdict, hold_was_right and writer come from a check by hand, else the session''s receipt, else the supply verdict of a model, and are NULL until one is there. The writer of a check by hand is unknown, so it is shown and no rate counts it.';
-- Resolve the family once per session using the same definition at selection and at review.
CREATE FUNCTION decisions.lesson_task_families(ids bigint[])
RETURNS TABLE (session_id bigint, family text, cohort text)
LANGUAGE SQL STABLE AS $families$
WITH RECURSIVE
up(session_id,id,depth) AS (
    SELECT DISTINCT id, id, 0 FROM unnest(ids) input(id)
    UNION ALL
    SELECT up.session_id, coalesce(s.parent_session_id, asker.id), up.depth + 1
      FROM up
      JOIN sessions.sessions s ON s.id = up.id
      LEFT JOIN sessions.sessions asker
        ON asker.session_uuid = CASE WHEN s.launched_for ->> 'asker' ~* '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$'
                                     THEN (s.launched_for ->> 'asker')::uuid END
     WHERE up.depth < 50 AND coalesce(s.parent_session_id, asker.id) IS NOT NULL
),
families AS (
    SELECT up.session_id,
           coalesce('issue:' || (array_agg(work.issue ORDER BY up.depth) FILTER (WHERE work.issue <> ''))[1],
                    'run:' || (array_agg(work.run ORDER BY up.depth) FILTER (WHERE work.run <> ''))[1],
                    'session:' || (array_agg(up.id ORDER BY up.depth DESC))[1]) AS family
      FROM up
      JOIN sessions.sessions s ON s.id = up.id
     CROSS JOIN LATERAL (
           SELECT lower(btrim(s.launched_for ->> 'issue')), lower(btrim(s.launched_for ->> 'run_id'))
           ) work(issue, run)
     GROUP BY up.session_id
)
SELECT f.session_id, f.family,
       concat_ws('/', s.client, s.kind, s.launcher)
  FROM families f
  JOIN sessions.sessions s ON s.id = f.session_id
$families$;

ALTER TABLE decisions.lesson_draw_outcomes ADD COLUMN action_succeeded boolean;
COMMENT ON COLUMN decisions.lesson_draw_outcomes.action_succeeded IS
    'Whether the requested action returned a successful result. NULL if no action or outcome is known.';
