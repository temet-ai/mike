-- #719: which turn a message answers is written down, with what says so.
--
-- A message was taken for the reply to the turn right before it. One that quotes an older answer was then
-- left out of the last turn's verdict, but the older turn never got it. A message that came as the answer
-- ended counted as a reply to an answer its author may not have read.
--
--   memory.reply_links     one row per message: what its text says, and what the operator says
--   memory.reply_links_v   the link in force; the operator counts before a fitted model, that before the text
--   memory.live_corrections_v  the corrections in force: the verdict's own message still answers the turn
--
-- While a link is open, what the judge read from the message is kept and does not count: the turn shows
-- unclear, and nothing takes it for a correction. It counts once the operator settles the link.
--
-- The facts builder gives a turn the message that is linked to it. The verdicts, the ask ledger and the
-- lessons follow the facts, so a changed link opens both turns for judging again.
SET LOCAL lock_timeout = '2s';

CREATE TABLE memory.reply_links (
    message_id      bigint      PRIMARY KEY REFERENCES requests.requests (id) ON DELETE CASCADE,
    session_id      bigint      NOT NULL REFERENCES sessions.sessions (id) ON DELETE CASCADE,
    later_turn_id   bigint      REFERENCES memory.operator_turns (id) ON DELETE SET NULL,
    earlier_turn_id bigint      REFERENCES memory.operator_turns (id) ON DELETE SET NULL,
    read_as         text,
    is_quoted       boolean     NOT NULL,
    open_because    text,
    seconds_after   real,
    read_at         timestamptz NOT NULL,
    fitted_as       text,
    said_as         text,
    said_by_check   bigint      REFERENCES decisions.blind_checks (id) ON DELETE SET NULL,
    asked_at        timestamptz,
    changed_at      timestamptz,
    CONSTRAINT reply_links_read_as_check CHECK (read_as IN ('the_later_exchange', 'the_earlier_exchange')),
    CONSTRAINT reply_links_fitted_as_check CHECK (
        fitted_as IN ('the_later_exchange', 'the_earlier_exchange', 'neither')),
    CONSTRAINT reply_links_said_as_check CHECK (
        said_as IN ('the_later_exchange', 'the_earlier_exchange', 'neither')),
    CONSTRAINT reply_links_open_because_check CHECK (open_because IN ('typed_ahead', 'several_quotes')),
    CONSTRAINT reply_links_two_turns CHECK (later_turn_id <> earlier_turn_id)
);

CREATE INDEX idx_reply_links_session ON memory.reply_links (session_id);
CREATE INDEX idx_reply_links_later_turn ON memory.reply_links (later_turn_id);
CREATE INDEX idx_reply_links_earlier_turn ON memory.reply_links (earlier_turn_id);
CREATE INDEX idx_reply_links_said_by ON memory.reply_links (said_by_check) WHERE said_by_check IS NOT NULL;
CREATE INDEX idx_reply_links_changed ON memory.reply_links (changed_at) WHERE changed_at IS NOT NULL;

COMMENT ON TABLE memory.reply_links IS
'Which turn each message of a person answers. later_turn_id and earlier_turn_id are the two exchanges it can be about. read_as is what the text says, fitted_as what a fitted model says of an open one, said_as what the operator answered in a blind check. Nothing is overwritten by a stronger source, so an answer that is taken back leaves the weaker one in force.';
COMMENT ON COLUMN memory.reply_links.message_id IS
'The request the message opened. Its turn starts with the same request.';
COMMENT ON COLUMN memory.reply_links.later_turn_id IS
'The turn before the message that a person or a program opened, or the newest of the turns it quotes when it quotes several older ones.';
COMMENT ON COLUMN memory.reply_links.earlier_turn_id IS
'The turn before that one, or the older turn the message quotes.';
COMMENT ON COLUMN memory.reply_links.read_as IS
'NULL when the text does not say: it quotes several older answers.';
COMMENT ON COLUMN memory.reply_links.open_because IS
'Why the text alone does not settle the link. typed_ahead: the message came as the answer ended, within two seconds of it or before, so its author may have written it before reading the answer. It is no proof that they had not read it. several_quotes: it quotes more than one older answer.';
COMMENT ON COLUMN memory.reply_links.seconds_after IS
'Seconds between the end of the session''s last request and the message.';
COMMENT ON COLUMN memory.reply_links.changed_at IS
'When the link in force last became another than the order of the messages gives. Facts built before it are built again. NULL when it never did.';

CREATE VIEW memory.reply_links_v AS
SELECT k.message_id, k.session_id, k.later_turn_id, k.earlier_turn_id, w.says,
       CASE w.says WHEN 'the_later_exchange' THEN k.later_turn_id
                   WHEN 'the_earlier_exchange' THEN k.earlier_turn_id END AS turn_id,
       CASE WHEN k.said_as IS NOT NULL THEN 'operator'
            WHEN k.open_because IS NOT NULL AND k.fitted_as IS NOT NULL THEN 'fitted_model'
            WHEN k.is_quoted THEN 'quote'
            ELSE 'order' END AS source,
       k.said_as IS NULL AND k.fitted_as IS NULL AND k.open_because IS NOT NULL AS is_open,
       k.open_because, k.changed_at
  FROM memory.reply_links k
 CROSS JOIN LATERAL (
       SELECT CASE WHEN k.said_as IS NOT NULL THEN k.said_as
                   WHEN k.open_because IS NOT NULL AND k.fitted_as IS NOT NULL THEN k.fitted_as
                   ELSE k.read_as END AS says) w;

COMMENT ON VIEW memory.reply_links_v IS
'The link in force for each message. turn_id is the turn it answers; NULL when it answers neither exchange, or when nobody can tell (says is then NULL). source says what decided: operator, fitted_model, quote or order. While is_open holds, nothing may take the message for a reaction to the turn.';

CREATE FUNCTION memory.still_answers(message bigint, turn bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT EXISTS (
    SELECT 1
      FROM memory.reply_links_v k
      JOIN memory.operator_turns m ON m.start_request_id = k.message_id
      JOIN memory.turn_facts f ON f.operator_turn_id = m.id AND f.prompt_kind = 'genuine'
     WHERE k.message_id = message AND k.turn_id = turn AND NOT k.is_open)
$$;

COMMENT ON FUNCTION memory.still_answers(bigint, bigint) IS
'Whether a message a person wrote is linked to this turn and nothing leaves the link open. A turn can have two replies: the one right after it and a later one that quotes it. A correction in the first stands when the second one is judged.';

CREATE VIEW memory.live_corrections_v AS
SELECT v.id, v.operator_turn_id, v.next_genuine_request_id AS message_id, v.projected, v.created_at
  FROM memory.turn_verdicts v
  JOIN memory.turn_facts f ON f.operator_turn_id = v.operator_turn_id
                          AND f.next_genuine_request_id = v.next_genuine_request_id
 WHERE v.mode = 'live'
   AND v.reaction = 'corrected'
   AND NOT EXISTS (SELECT 1 FROM memory.reply_links_v k
                    WHERE k.message_id = v.next_genuine_request_id AND k.is_open)
   AND NOT EXISTS (SELECT 1 FROM memory.turn_verdicts n
                    WHERE n.operator_turn_id = v.operator_turn_id
                      AND n.mode = 'live'
                      AND n.reaction IS NOT NULL
                      AND n.next_genuine_request_id = v.next_genuine_request_id
                      AND n.id > v.id);

COMMENT ON VIEW memory.live_corrections_v IS
'The corrections in force: the newest live verdict on a turn and its reply, when it says corrected, the reply is still the turn''s, and the link between them is not open. Read this, and not memory.turn_verdicts, to take a reply for a correction: a verdict stays when its message moves to another turn.';

CREATE OR REPLACE VIEW memory.live_turn_verdicts_v AS
SELECT v.id, v.operator_turn_id, v.session_id,
       CASE WHEN k.is_open AND v.reaction <> 'no_response' THEN 'unclear' ELSE v.reaction END AS reaction,
       v.unmet_ask, v.rationale, v.created_at, t.project_id, v.search_tsv
  FROM memory.turn_verdicts v
  JOIN memory.operator_turns t ON t.id = v.operator_turn_id
  LEFT JOIN memory.reply_links_v k ON k.message_id = v.next_genuine_request_id
 WHERE v.mode = 'live'
   AND NOT EXISTS (SELECT 1 FROM memory.turn_verdicts n
                    WHERE n.operator_turn_id = v.operator_turn_id
                      AND n.mode = 'live'
                      AND (n.created_at, n.id) > (v.created_at, v.id))
   AND (k.message_id IS NULL OR k.source = 'order' OR k.turn_id IS NOT DISTINCT FROM v.operator_turn_id);

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('correction_classifier', 'answers_turn', '{"*": 0.8}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
