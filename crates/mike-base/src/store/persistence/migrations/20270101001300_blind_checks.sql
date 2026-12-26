-- A blind check: the operator judges one of mike's decisions without seeing what mike answered.
--
-- The check belongs to one interactive session from the draw on. Its facts are shown on a local page only.
-- The answer is a prompt the operator types in that session: "blind check 12: yes" and nothing else.
-- Everything that makes such a prompt a proof is in decisions.blind_replies, and is read again each time.

CREATE TABLE decisions.answers_shown (
    item_id  bigint      PRIMARY KEY REFERENCES decisions.items (id) ON DELETE RESTRICT,
    shown_at timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE decisions.answers_shown IS
    'Items whose answer the Decisions page has shown, and since when. Nobody can judge such an item blind any more.';

CREATE TABLE decisions.blind_checks (
    id             bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    item_id        bigint      NOT NULL UNIQUE REFERENCES decisions.items (id) ON DELETE RESTRICT,
    key            uuid        NOT NULL UNIQUE DEFAULT gen_random_uuid(),
    session_id     bigint      NOT NULL,
    offered        jsonb       NOT NULL,
    stratum        text        NOT NULL,
    chance         float8      NOT NULL,
    is_uniform     boolean     NOT NULL DEFAULT false,
    drawn_at       timestamptz NOT NULL DEFAULT now(),
    opened_at      timestamptz,
    said_at        timestamptz,
    answered_at    timestamptz,
    answer         text,
    proof          text,
    CONSTRAINT blind_checks_offered_check CHECK (jsonb_typeof(offered) = 'array' AND jsonb_array_length(offered) > 1),
    CONSTRAINT blind_checks_stratum_check CHECK (stratum IN ('uncertain', 'confident', 'settled')),
    CONSTRAINT blind_checks_chance_check CHECK (chance > 0 AND chance <= 1),
    CONSTRAINT blind_checks_answered_whole CHECK (num_nonnulls(said_at, answered_at, answer, proof) IN (0, 4)),
    CONSTRAINT blind_checks_opened_first CHECK (opened_at >= drawn_at AND (said_at IS NULL OR said_at > opened_at)),
    CONSTRAINT blind_checks_proof_check CHECK (proof ~ ('^check:' || id || '/turn:[0-9]{1,18}$'))
);

CREATE INDEX idx_blind_checks_answered ON decisions.blind_checks (answered_at)
    WHERE answered_at IS NOT NULL;
CREATE INDEX idx_blind_checks_open ON decisions.blind_checks (drawn_at)
    WHERE answered_at IS NULL;

COMMENT ON TABLE decisions.blind_checks IS
    'Decisions the operator judges without seeing what mike answered. session_id: the one session whose prompts can answer it. offered: the words that count as an answer and the value each stands for, fixed at the draw. opened_at: when the page first showed the facts. proof: check:<id>/turn:<id>, the prompt that is the answer; said_at is when it was typed. is_uniform: a random draw from the half of all items that only random draws may take, so these checks are a fair sample. The others are hard cases picked on purpose and say nothing about how often mike is right. chance is the probability of this draw. stratum settled: code had settled the decision, which says nothing about this question; never a random draw.';

CREATE FUNCTION decisions.keep_blind_check_as_drawn()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.id, NEW.item_id, NEW.key, NEW.session_id, NEW.offered, NEW.stratum, NEW.chance, NEW.is_uniform, NEW.drawn_at)
       IS DISTINCT FROM
       (OLD.id, OLD.item_id, OLD.key, OLD.session_id, OLD.offered, OLD.stratum, OLD.chance, OLD.is_uniform, OLD.drawn_at)
       OR (OLD.opened_at IS NOT NULL AND NEW.opened_at IS DISTINCT FROM OLD.opened_at)
       OR (OLD.proof IS NOT NULL AND (NEW.said_at, NEW.answered_at, NEW.answer, NEW.proof)
                       IS DISTINCT FROM (OLD.said_at, OLD.answered_at, OLD.answer, OLD.proof)) THEN
        RAISE EXCEPTION 'blind check % cannot be changed after it was drawn, opened or answered', OLD.id;
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_blind_check_as_drawn BEFORE UPDATE ON decisions.blind_checks
    FOR EACH ROW EXECUTE FUNCTION decisions.keep_blind_check_as_drawn();

CREATE FUNCTION decisions.is_typed_by_the_operator(of_turn bigint)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM memory.operator_turns t
          JOIN memory.turn_facts f ON f.operator_turn_id = t.id
          JOIN sessions.sessions s ON s.id = t.session_id
         WHERE t.id = of_turn
           AND t.opened_by = 'operator'
           AND f.prompt_kind = 'genuine'
           AND NOT sessions.is_driven_by_a_program(s.launcher, s.cwd))
$$;

COMMENT ON FUNCTION decisions.is_typed_by_the_operator(bigint) IS
    'Whether the prompt of this turn is known to be the operator''s own. True only when the turn is there and every fact says so. False for a missing turn, an unknown author, a turn filed as a program''s and a session that a program drives.';

CREATE FUNCTION decisions.item_is_left_out(of_item bigint)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.items i
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
         WHERE i.id = of_item
           AND eval.is_excluded(coalesce(i.session_id, o.session_id), coalesce(i.operator_turn_id, o.operator_turn_id)))
$$;

COMMENT ON FUNCTION decisions.item_is_left_out(bigint) IS
    'Whether an exclusion covers what this item is about.';

CREATE FUNCTION decisions.is_a_reviewers_session(of_session bigint)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM sessions.sessions s
         WHERE s.id = of_session
           AND s.kind = 'interactive'
           AND NOT sessions.is_driven_by_a_program(s.launcher, s.cwd)
           AND NOT eval.is_excluded(s.id, NULL))
$$;

COMMENT ON FUNCTION decisions.is_a_reviewers_session(bigint) IS
    'Whether prompts of this session can answer a blind check: a person''s interactive session that no program drives and no exclusion covers. False for an unknown session or kind.';

CREATE FUNCTION decisions.blind_offer(question jsonb, options jsonb)
RETURNS jsonb LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_agg(jsonb_build_object('answer', w.word, 'value', w.value) ORDER BY w.place)
      FROM (SELECT 'yes' AS word, 'true' AS value, 0::bigint AS place WHERE question ->> 'type' = 'noul'
            UNION ALL
            SELECT 'no', 'false', 1 WHERE question ->> 'type' = 'noul'
            UNION ALL
            SELECT c.name, c.name,
                   coalesce((SELECT min(o.place)
                               FROM jsonb_array_elements_text(
                                    CASE WHEN jsonb_typeof(options) = 'array' THEN options ELSE '[]' END)
                                    WITH ORDINALITY AS o(name, place)
                              WHERE o.name = c.name), 1000) * 1000 + row_number() OVER (ORDER BY c.name)
              FROM jsonb_object_keys(CASE WHEN question ->> 'type' = 'choice' THEN question -> 'criteria'
                                          ELSE '{}' END) AS c(name)
             WHERE c.name <> 'unsure'
            UNION ALL
            SELECT (n.level - 1)::text, (n.level - 1)::text, n.level
              FROM jsonb_array_elements(CASE WHEN question ->> 'type' = 'score' THEN question -> 'criteria'
                                             ELSE '[]' END) WITH ORDINALITY AS n(words, level)
            UNION ALL
            SELECT 'unsure', 'unsure', 9000000000000000000) w
$$;

COMMENT ON FUNCTION decisions.blind_offer(jsonb, jsonb) IS
    'The words that answer a question and the value each stands for, in the order the question offered them, "unsure" last.';

CREATE FUNCTION decisions.blind_words(prompt text, check_id bigint)
RETURNS text LANGUAGE sql IMMUTABLE AS $$
    SELECT substring(btrim(prompt, E' \t\r\n') FROM '^[Bb]lind check ' || check_id || ': ([^\s][^\r\n]*)$')
$$;

COMMENT ON FUNCTION decisions.blind_words(text, bigint) IS
    'What a prompt answers to this check, when the whole prompt is "blind check <id>: <answer>". NULL when anything stands before or after it, on another line, or around it.';

CREATE FUNCTION decisions.answer_was_shown(of_item bigint, until timestamptz)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.items own
          JOIN decisions.opportunities asked ON asked.id = own.opportunity_id
          JOIN decisions.items i ON i.item_key = own.item_key AND i.axis = own.axis
          JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.point = asked.point
          JOIN decisions.answers_shown a ON a.item_id = i.id
         WHERE own.id = of_item
           AND a.shown_at <= until)
$$;

COMMENT ON FUNCTION decisions.answer_was_shown(bigint, timestamptz) IS
    'Whether the Decisions page had shown mike''s answer about this thing by then, in this decision or in another one that asked the same.';

CREATE FUNCTION decisions.blind_is_independent(check_id bigint, until timestamptz)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT NOT decisions.answer_was_shown(b.item_id, until)
       AND NOT EXISTS (
               SELECT 1
                 FROM tools.uses u
                WHERE u.session_id = b.session_id
                  AND u.created_at > b.drawn_at
                  AND u.created_at <= until
                  AND u.tool_name <> 'Skill'
                  AND u.input::text ~* ('blind[-_ ]checks?|api/decisions|/decisions/|\mdecisions\.|claude_proxy|' || b.key)
                  AND coalesce(u.input ->> 'command', '')
                      !~ '^\s*(\S*/)?blind-check\s+(status|draw\s+[a-z_]+)\s*$')
       AND NOT EXISTS (
               SELECT 1
                 FROM responses.stream_blocks w
                WHERE w.session_id = b.session_id
                  AND w.arrived_at > b.drawn_at
                  AND w.arrived_at <= until
                  AND w.content ~* ('blind check ' || b.id || '\s*:'))
       AND NOT EXISTS (
               SELECT 1
                 FROM memory.operator_turns t
                WHERE t.session_id = b.session_id
                  AND t.created_at > b.drawn_at
                  AND t.created_at <= until
                  AND t.opened_by IS DISTINCT FROM 'operator'
                  AND t.user_prompt ~* ('\mblind check\s+' || b.id || '\M|' || b.key))
      FROM decisions.blind_checks b
     WHERE b.id = check_id
$$;

COMMENT ON FUNCTION decisions.blind_is_independent(bigint, timestamptz) IS
    'Whether nothing gave the answer away until then, as far as mike can see: the Decisions page did not show it, no tool call of the session reached for decisions or this check, the assistant wrote out no reply to it, and no program sent a message about it. It guards against accidents. It cannot see what a person or program did outside mike.';

CREATE FUNCTION decisions.blind_replies(check_id bigint)
RETURNS TABLE (turn_id bigint, said_at timestamptz, value text, refused_because text)
LANGUAGE sql STABLE AS $$
    SELECT t.id, t.created_at, o.value,
           CASE
               WHEN t.opened_by = 'operator' AND f.operator_turn_id IS NULL THEN 'not_filed_yet'
               WHEN NOT (decisions.is_typed_by_the_operator(t.id)
                         AND decisions.is_a_reviewers_session(b.session_id)
                         AND NOT eval.is_excluded(b.session_id, t.id)) THEN 'author_unknown'
               WHEN t.user_prompt ~* '<pasted_content' THEN 'pasted'
               WHEN decisions.blind_words(t.user_prompt, b.id) IS NULL THEN 'more_than_the_answer'
               WHEN o.value IS NULL THEN 'not_an_answer'
               WHEN b.opened_at IS NULL OR t.created_at <= b.opened_at THEN 'before_the_page_opened'
               WHEN NOT decisions.blind_is_independent(b.id, t.created_at) THEN 'not_independent'
           END
      FROM decisions.blind_checks b
      JOIN memory.operator_turns t ON t.session_id = b.session_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      LEFT JOIN LATERAL (
           SELECT w ->> 'value' AS value
             FROM jsonb_array_elements(b.offered) w
            WHERE w ->> 'answer' = decisions.blind_words(t.user_prompt, b.id)
           ) o ON true
     WHERE b.id = check_id
       AND t.created_at > b.drawn_at
       AND t.created_at <= b.drawn_at + interval '7 days'
       AND t.user_prompt ~* ('\mblind check\s+' || b.id || '\M')
$$;

COMMENT ON FUNCTION decisions.blind_replies(bigint) IS
    'Every prompt of the check''s own session that names the check, with the value it gives. refused_because is NULL when it proves the operator''s own answer. Anything that is not known counts against it.';

CREATE FUNCTION decisions.blind_state(check_id bigint)
RETURNS TABLE (state text, why text, value text, turn_id bigint, said_at timestamptz)
LANGUAGE sql STABLE AS $$
    WITH replies AS MATERIALIZED (
        SELECT * FROM decisions.blind_replies(check_id)
    ), valid AS (
        SELECT * FROM replies r WHERE r.refused_because IS NULL
    ), usable AS (
        SELECT b.*, NOT decisions.item_is_left_out(b.item_id) AS is_usable,
               EXISTS (SELECT 1 FROM decisions.decided_items d
                        WHERE d.item_id = b.item_id AND d.state IS NOT NULL) AS has_its_facts
          FROM decisions.blind_checks b
         WHERE b.id = check_id
    ), kept AS (
        SELECT u.proof, r.refused_because AS why, v.turn_id AS valid_turn
          FROM usable u
          LEFT JOIN replies r ON u.proof = 'check:' || u.id || '/turn:' || r.turn_id
          LEFT JOIN valid v ON v.turn_id = r.turn_id AND v.value = u.answer AND v.said_at = u.said_at
         WHERE u.proof IS NOT NULL
    ), found AS (
        SELECT v.*, (SELECT count(DISTINCT x.value) FROM valid x) > 1 AS is_contradicted
          FROM valid v ORDER BY v.said_at, v.turn_id LIMIT 1
    ), refused AS (
        SELECT r.* FROM replies r
         WHERE r.refused_because <> 'not_filed_yet' ORDER BY r.said_at DESC, r.turn_id DESC LIMIT 1
    )
    SELECT CASE WHEN u.proof IS NOT NULL
                THEN CASE WHEN u.is_usable AND k.valid_turn IS NOT NULL AND NOT f.is_contradicted THEN 'stored'
                          ELSE 'taken_back' END
                WHEN NOT (u.is_usable AND u.has_its_facts AND decisions.is_a_reviewers_session(u.session_id)) THEN 'closed'
                WHEN f.is_contradicted THEN 'unknown'
                WHEN f.turn_id IS NOT NULL THEN 'ready'
                WHEN now() > u.drawn_at + interval '7 days'
                     OR EXISTS (SELECT 1 FROM sessions.sessions s WHERE s.id = u.session_id AND s.ended_at IS NOT NULL)
                THEN 'closed'
                WHEN r.turn_id IS NOT NULL THEN 'unknown'
                ELSE 'waiting' END,
           CASE WHEN f.is_contradicted THEN 'answered_twice'
                WHEN u.proof IS NOT NULL AND NOT u.is_usable THEN 'left_out'
                WHEN u.proof IS NOT NULL AND k.valid_turn IS NULL THEN coalesce(k.why, 'not_the_same_reply')
                WHEN u.proof IS NULL AND f.turn_id IS NULL THEN r.refused_because END,
           coalesce(u.answer, f.value), coalesce(f.turn_id, r.turn_id), coalesce(u.said_at, f.said_at, r.said_at)
      FROM usable u
      LEFT JOIN kept k ON true
      LEFT JOIN found f ON true
      LEFT JOIN refused r ON true
$$;

COMMENT ON FUNCTION decisions.blind_state(bigint) IS
    'Where a check stands now. ready: a valid reply is there and can be stored. stored: the stored answer still has its proof, from the same prompt with the same words at the same time. taken_back: it has not, or a valid reply with another answer came as well. unknown: only replies that prove nothing. waiting: no reply. closed: none can come any more.';

CREATE FUNCTION decisions.blind_proof_stands(proof text)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.blind_checks b
         CROSS JOIN LATERAL decisions.blind_state(b.id) s
         WHERE b.id = CASE WHEN $1 ~ '^check:[0-9]{1,18}/turn:[0-9]{1,18}$'
                           THEN split_part(split_part($1, '/', 1), ':', 2)::bigint END
           AND b.proof = $1
           AND s.state = 'stored')
$$;

COMMENT ON FUNCTION decisions.blind_proof_stands(text) IS
    'Whether the answer to a blind check is still proven to be the operator''s. A proof names its check, so it stands for that check alone. True only while decisions.blind_state is stored. False for a proof that is NULL, malformed or belongs to no check.';

CREATE FUNCTION decisions.acted_on(question jsonb, effective jsonb)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE WHEN CASE question ->> 'type'
                          WHEN 'noul' THEN a.said IN ('true', 'false')
                          WHEN 'choice' THEN question -> 'criteria' ? a.said
                          WHEN 'score' THEN a.said IN (
                               SELECT (n.level - 1)::text
                                 FROM jsonb_array_elements(question -> 'criteria')
                                      WITH ORDINALITY AS n(words, level))
                     END THEN a.said END
      FROM (SELECT effective #>> '{}' AS said) a
$$;

COMMENT ON FUNCTION decisions.acted_on(jsonb, jsonb) IS
    'The answer mike acted on, when its effect gives it in the words of the question. NULL when it is not known, or stored in other words, such as a probability. The raw answer of the model is no substitute: mike may have held it back.';

CREATE FUNCTION decisions.blind_source(is_uniform boolean)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE WHEN is_uniform THEN 'blind_check' ELSE 'blind_check_hard' END
$$;

COMMENT ON FUNCTION decisions.blind_source(boolean) IS
    'The source of an answer to a blind check. Hard cases have a name of their own, so that a row for blind_check in decisions.learning_sources never lets them in.';

CREATE VIEW decisions.blind_observations AS
SELECT b.id AS check_id, b.item_id, p.stands,
       jsonb_build_object(
           'point', o.point, 'axis', i.axis, 'item_key', i.item_key,
           'state', CASE WHEN b.answer = 'unsure' THEN 'unknown' ELSE 'settled' END,
           'value', nullif(b.answer, 'unsure'),
           'writer', 'operator', 'source', decisions.blind_source(b.is_uniform), 'source_version', 1,
           'source_key', 'blind_check:' || b.id,
           'assisted', false, 'partial', NOT b.is_uniform,
           'observed_at', b.answered_at, 'available_at', b.answered_at,
           'detail', jsonb_build_object('proof', b.proof, 'chance', b.chance, 'stratum', b.stratum,
                                       'is_uniform', b.is_uniform),
           'withdrawn', NOT p.stands) AS observation
  FROM decisions.blind_checks b
  JOIN decisions.items i ON i.id = b.item_id
  JOIN decisions.opportunities o ON o.id = i.opportunity_id
 CROSS JOIN LATERAL (SELECT decisions.blind_proof_stands(b.proof) AS stands) p
 WHERE b.answered_at IS NOT NULL;

COMMENT ON VIEW decisions.blind_observations IS
    'Each answered blind check as an observation for decisions.observe. It is withdrawn once its proof no longer stands.';
