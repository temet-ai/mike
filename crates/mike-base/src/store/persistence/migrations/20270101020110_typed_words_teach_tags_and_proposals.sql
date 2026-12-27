-- #718: three sources for two points that only blind checks could teach.
--
--   typed_disposition     proposal_order. He typed the number of a proposal and what is to become of it, and
--                         the decision recorded within a day says the same. A recorded decision alone proves
--                         no author: both decisions on directive proposals so far came from a program that
--                         sent the web app's origin.
--   stated_mistake        semantic_tag. He states a mistake outright, and the record of the corrected turn's
--                         tool calls, which the question does not show, bears him out for one pattern only.
--   retracted_correction  semantic_tag. In his next message he says that the correction was his mistake and
--                         complains about nothing else, so it matches no pattern.
--
-- All three find cases by plain wording, which are easier than what the points are asked. They train, and
-- put no model in force.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('proposal_order', '*', 'typed_disposition', 1, 'operator', 'fit',
     'What the operator typed about a proposal by its number: accept, reject or duplicate. The decision recorded in the day after says the same.',
     'He gives the answer to the question himself, and no list had shown him a guess beside that proposal.',
     false),
    ('semantic_tag', 'correction_*', 'stated_mistake', 1, 'operator', 'fit',
     'A mistake the operator states outright, where the tool calls of the corrected turn show it.',
     'The tool calls are not in the question. Neither the pattern examples nor an earlier tag is read.',
     false),
    ('semantic_tag', 'correction_*', 'retracted_correction', 1, 'operator', 'fit',
     'The operator''s next message, where it says the correction was his own mistake and complains about nothing else.',
     'It comes after the correction and is not in the question.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;

UPDATE decisions.learning_sources
   SET observes = 'What was decided on a proposal in the web app, where a list had shown it without a guess beside it.',
       reason = 'Kept to look at. The web app does not know who decides, and a program can send its origin.',
       whole_point = false
 WHERE (point, axis, source) = ('proposal_order', '*', 'operator_decision');

-- A question about a pattern is one about something the operator said. Of the 744 asked by 27 December 2026,
-- 22 were about a message of a program: the tagger looked at the kind of the prompt and not at who had opened
-- the turn, and for 21 of them the kind was put right only after the question. Those questions stay as they
-- are. None is asked, drawn for a blind check or taken as an example any more.
CREATE FUNCTION decisions.is_typed_correction(of_item_key text)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM memory.semantic_items i
         WHERE i.id = substring(of_item_key FROM '^(?:correction|semantic_item):([0-9]{1,18})$')::bigint
           AND decisions.is_typed_by_the_operator(i.operator_turn_id))
$$;

COMMENT ON FUNCTION decisions.is_typed_correction(text) IS
    'Whether the message a semantic_tag question is about is known to be the operator''s own, as the facts are now. False for a key of any other kind.';
