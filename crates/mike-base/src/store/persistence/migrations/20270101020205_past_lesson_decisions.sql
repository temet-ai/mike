-- #718: lesson selection learns from the prompts mike decided on before a decision knew its request.
--
-- The decisions of before 26 December 2026 were filled in from their records. They name no request, so nothing they
-- kept back could be read, although the session's whole turn is captured. The words of the prompt are in the record,
-- and in one session they lead to one turn.
SET LOCAL lock_timeout = '2s';

CREATE TABLE decisions.past_lesson_requests (
    opportunity_id uuid PRIMARY KEY REFERENCES decisions.opportunities (id) ON DELETE CASCADE,
    request_id bigint REFERENCES requests.requests (id) ON DELETE CASCADE,
    checked_at timestamptz NOT NULL
);

CREATE INDEX idx_past_lesson_requests_request ON decisions.past_lesson_requests (request_id);

COMMENT ON TABLE decisions.past_lesson_requests IS
    'The request that a lesson decision was made for, where the decision was filled in from its record. The same rule as how = prompt in decisions.attempt_requests: the first request of the turn of the same session that began after the question with the whole words that were asked about. It is a table of its own, so what reads the live links sees no old decision.';
COMMENT ON COLUMN decisions.past_lesson_requests.request_id IS
    'NULL: it was looked for, and no turn or more than one has these words within ten minutes. It is never matched by time alone.';

-- What an old decision kept back for sure. The rules are those of decisions.lesson_holds. The words of the lesson
-- are in the record, up to the 700 characters that were asked about, so a lesson that says something else by now is
-- not here, and the revision given is the one with those words.
CREATE VIEW decisions.past_lesson_holds AS
SELECT n.id AS item_id, n.question_key, o.id AS opportunity_id, o.variant, o.session_id, a.id AS attempt_id,
       a.asked_at, e.action, q.id AS request_id, q.operator_turn_id AS turn_id,
       q.claude_code_agent_id AS agent, q.created_at AS began_at, l.id AS lesson_id, l.revision AS lesson_revision
  FROM decisions.past_lesson_requests past
  JOIN decisions.opportunities o ON o.id = past.opportunity_id
  JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active' AND a.outcome = 'answered'
  JOIN decisions.records said ON said.id = a.record_id
  JOIN requests.requests q ON q.id = past.request_id AND q.session_id = o.session_id
  JOIN decisions.items n ON n.opportunity_id = o.id AND n.left_out_by IS NULL
  JOIN decisions.effects e
    ON e.attempt_id = a.id AND e.item_id = n.id AND e.consumer = 'lesson_supply'
   AND e.action IN ('held', 'not_yet') AND e.failure IS NULL AND e.overridden_by IS NULL
  JOIN memory.lessons l
    ON l.id = CASE WHEN n.question_key ~ '^lesson_[0-9]{1,18}$' THEN split_part(n.question_key, '_', 2)::bigint END
   AND left(l.text, 700) = said.state -> 'lessons' -> l.id::text ->> 'text'
  JOIN memory.operator_turns turn ON turn.id = q.operator_turn_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = turn.id
  LEFT JOIN requests.requests next ON next.id = f.next_genuine_request_id
 WHERE o.point = 'lesson_supply' AND o.origin = 'backfill' AND o.mode = 'on'
   AND NOT EXISTS (
       SELECT 1
         FROM memory.supplied_items i
         JOIN requests.requests c ON c.id = i.request_id
        WHERE i.session_id = o.session_id AND i.lesson_id = l.id
          AND (c.operator_turn_id = turn.id OR c.operator_turn_id = ANY (f.reply_window_segment_ids)))
   AND NOT EXISTS (
       SELECT 1
         FROM decisions.opportunities other
         JOIN decisions.items m ON m.opportunity_id = other.id AND m.question_key = n.question_key
         JOIN decisions.effects sent ON sent.item_id = m.id AND sent.action = 'sent'
         JOIN decisions.attempts b ON b.id = sent.attempt_id
        WHERE other.point = 'lesson_supply' AND other.session_id = o.session_id
          AND b.asked_at >= a.asked_at - interval '10 minutes'
          AND (next.id IS NULL OR b.asked_at < next.created_at));

COMMENT ON VIEW decisions.past_lesson_holds IS
    'The lessons that an old decision kept back for sure, with the columns of decisions.lesson_holds: mike acted on the answer, the lesson still says what was asked about, and nothing says that it got to the session before the operator''s next message. A decision to send it from ten minutes before the question on counts as sent, whichever prompt it was for.';

INSERT INTO decisions.lesson_receipt_sources (source, observes) VALUES
    ('lesson_action_v3', 'As lesson_action_v2.'),
    ('lesson_moment_v3',
     'As lesson_moment_v2, and also for a moment that is one command ("before running `tool step`"), alone or beside an activity. A call that runs it is the moment, but not to show its help or as a dry run. A window in whose prompts and calls the words of that command come up nowhere in their order never came to it.');

INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('lesson_supply', '*', 'lesson_past_hold', 1, 'session', 'fit',
     'The same as lesson_kept_back for a decision of before decisions knew their request (decisions.past_lesson_holds).',
     'Fit only, and only from before the calibration and test weeks. What mike saw at the time was not kept, so the inputs are worked out again from what was known then. Only a lesson whose text could have shown either answer counts, so it does not stand for every lesson.',
     false);
