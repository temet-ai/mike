-- #718: learning_examples kept the raw text of turns, mails and lessons in rows that never change, so a
-- text stayed after its source was erased, changed or excluded. The text moves to a table of its own where
-- it can be erased, each example names the rows it came from, and those are checked again before every use.
SET LOCAL lock_timeout = '5s';

DROP VIEW decisions.learning_evidence;

ALTER TABLE decisions.learning_examples
    DROP COLUMN ask,
    ADD COLUMN origins    jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(origins) = 'array'),
    ADD COLUMN ask_digest text  CHECK (ask_digest ~ '^[0-9a-f]{64}$');

COMMENT ON COLUMN decisions.learning_examples.origins IS
    'The rows this example was made from: [{"kind", "id", "digest"}]. digest is that of the text as it was; without one only whether the row stands is checked.';
COMMENT ON COLUMN decisions.learning_examples.ask_digest IS
    'SHA-256 of the state and questions this example was made from. The text itself is in decisions.learning_texts while it may be kept, or is built again from the origins.';

CREATE TABLE decisions.learning_texts (
    example_id bigint      PRIMARY KEY REFERENCES decisions.learning_examples (id) ON DELETE CASCADE,
    ask        jsonb       CHECK (jsonb_typeof(ask) = 'object'),
    expires_at timestamptz NOT NULL,
    erased_at  timestamptz,
    erased_why text        CHECK (erased_why IN ('replaced', 'withdrawn', 'expired')),
    CONSTRAINT learning_texts_kept_or_erased CHECK (num_nonnulls(ask, erased_at) = 1),
    CONSTRAINT learning_texts_erased_whole CHECK (num_nonnulls(erased_at, erased_why) IN (0, 2))
);

CREATE INDEX idx_learning_texts_kept ON decisions.learning_texts (expires_at) WHERE ask IS NOT NULL;

COMMENT ON TABLE decisions.learning_texts IS
    'The state and questions of an example, so that the model that answers today can be asked on a test case. A loan: erased when the example is replaced or withdrawn, and 60 days after the decision. Read it through decisions.learning_evidence.';

ALTER TABLE decisions.learning_replays
    ADD COLUMN answers jsonb CHECK (jsonb_typeof(answers) = 'object');

COMMENT ON COLUMN decisions.learning_replays.answers IS
    'Every answer of that call by question key: shares and the names of options, no sentence. A caller may read several together, so a fitted answer is put among them before it is compared. A loan like decisions.learning_texts: NULL once the example is replaced or withdrawn, and 60 days after the decision. When it is withdrawn, answer goes too and error says withdrawn.';

CREATE OR REPLACE FUNCTION decisions.learning_example_stays()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.features = '{}'::jsonb AND to_jsonb(NEW) - 'features' = to_jsonb(OLD) - 'features' THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'decisions.learning_examples rows do not change: insert the next revision'
        USING ERRCODE = 'integrity_constraint_violation';
END $$;

COMMENT ON FUNCTION decisions.learning_example_stays() IS
    'A row of decisions.learning_examples never changes, with one exception: its numbers are emptied when the example is withdrawn.';

CREATE FUNCTION decisions.learning_session_stands(of_session bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (SELECT 1 FROM sessions.sessions s WHERE s.id = of_session)
       AND NOT eval.is_excluded(of_session, NULL)
$$;

COMMENT ON FUNCTION decisions.learning_session_stands(bigint) IS
    'Whether learning may use this session: it is still there, and eval.population_exclusions does not leave the whole session out.';

CREATE FUNCTION decisions.learning_turn_stands(turn_id bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM memory.operator_turns t
          JOIN sessions.sessions s ON s.id = t.session_id
         WHERE t.id = turn_id
           AND NOT eval.is_excluded(t.session_id, t.id))
$$;

COMMENT ON FUNCTION decisions.learning_turn_stands(bigint) IS
    'Whether learning may use this turn: it and its session are still there, and eval.population_exclusions leaves neither out.';

CREATE FUNCTION decisions.learning_unknown_turn_stands(of_session bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT of_session IS NULL
        OR (EXISTS (SELECT 1 FROM sessions.sessions s WHERE s.id = of_session)
            AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                             WHERE x.session_id = of_session AND x.withdrawn_at IS NULL))
$$;

COMMENT ON FUNCTION decisions.learning_unknown_turn_stands(bigint) IS
    'Whether learning may use something of this session of which nobody knows the turn: only while neither the session nor any turn of it is left out.';

CREATE FUNCTION decisions.learning_request_stands(of_request bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM requests.requests r
         WHERE r.id = of_request
           AND CASE WHEN r.operator_turn_id IS NOT NULL
                    THEN decisions.learning_turn_stands(r.operator_turn_id)
                    ELSE decisions.learning_unknown_turn_stands(r.session_id) END)
$$;

COMMENT ON FUNCTION decisions.learning_request_stands(bigint) IS
    'Whether learning may use this request, and what the session said or did in it: it is still there, and neither its turn nor its session is left out. A request that names no turn counts for every turn of its session.';

CREATE FUNCTION decisions.learning_judged_turn_stands(turn_id bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT decisions.learning_turn_stands(turn_id)
$$;

COMMENT ON FUNCTION decisions.learning_judged_turn_stands(bigint) IS
    'Whether a turn may still be an example for the turn judge.';

CREATE FUNCTION decisions.learning_text_digest(words text)
RETURNS text LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT encode(sha256(convert_to(words, 'UTF8')), 'hex')
$$;

COMMENT ON FUNCTION decisions.learning_text_digest(text) IS
    'SHA-256 of a text as learning::origin_read takes it, so that a source can state the digest of what it read.';

CREATE FUNCTION decisions.learning_origin_now(of_kind text, of_id text)
RETURNS text LANGUAGE plpgsql STABLE PARALLEL SAFE AS $$
DECLARE
    is_number CONSTANT boolean := of_id ~ '^[0-9]{1,18}$';
    now_is text;
BEGIN
    IF of_kind = 'message' THEN
        IF of_id !~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' THEN
            RETURN NULL;
        END IF;
        SELECT decisions.learning_text_digest(m.body) INTO now_is
          FROM mailbox.messages m
         WHERE m.message_uuid = of_id::uuid
           AND (m.from_session_id IS NULL OR decisions.learning_session_stands(m.from_session_id))
           AND (m.to_session_id IS NULL OR decisions.learning_session_stands(m.to_session_id));
        RETURN now_is;
    ELSIF of_kind = 'project' THEN
        IF of_id !~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' THEN
            RETURN NULL;
        END IF;
        SELECT 'here' INTO now_is FROM projects.projects p WHERE p.project_uuid = of_id::uuid;
        RETURN now_is;
    ELSIF of_kind = 'thread_state' THEN
        IF of_id !~ '^[0-9]{1,18}@[0-9]{1,12}$' THEN
            RETURN NULL;
        END IF;
        SELECT decisions.learning_text_digest(
                   concat_ws(E'\n', s.tldr, s.where_we_are, s.next_up, s.blockers, s.open_questions))
          INTO now_is
          FROM work.thread_state s
         WHERE s.thread_id = split_part(of_id, '@', 1)::bigint
           AND extract(epoch FROM s.updated_at)::bigint = split_part(of_id, '@', 2)::bigint;
        RETURN now_is;
    ELSIF NOT is_number THEN
        RETURN NULL;
    ELSIF of_kind = 'turn' THEN
        SELECT decisions.learning_text_digest(coalesce(t.user_prompt, '')) INTO now_is
          FROM memory.operator_turns t
         WHERE t.id = of_id::bigint AND decisions.learning_turn_stands(t.id);
    ELSIF of_kind = 'turn_answer' THEN
        SELECT decisions.learning_text_digest(coalesce(
                   (SELECT said.answer FROM memory.turn_answers(ARRAY[t.id]) said), '')) INTO now_is
          FROM memory.operator_turns t
         WHERE t.id = of_id::bigint AND decisions.learning_turn_stands(t.id);
    ELSIF of_kind = 'judged_turn' THEN
        RETURN CASE WHEN decisions.learning_judged_turn_stands(of_id::bigint) THEN 'here' END;
    ELSIF of_kind = 'session' THEN
        RETURN CASE WHEN decisions.learning_session_stands(of_id::bigint) THEN 'here' END;
    ELSIF of_kind = 'lesson' THEN
        SELECT decisions.learning_text_digest(l.text) INTO now_is
          FROM memory.lessons l
         WHERE l.id = of_id::bigint
           AND (l.session_id IS NULL OR decisions.learning_session_stands(l.session_id))
           AND (l.source_turn_id IS NULL OR decisions.learning_turn_stands(l.source_turn_id));
    ELSIF of_kind = 'thread' THEN
        SELECT decisions.learning_text_digest(concat_ws(E'\n', w.title, w.goal)) INTO now_is
          FROM work.threads w
         WHERE w.id = of_id::bigint;
    ELSIF of_kind = 'thread_log' THEN
        SELECT decisions.learning_text_digest(coalesce(e.data::text, '')) INTO now_is
          FROM work.thread_log e
          LEFT JOIN sessions.sessions s ON s.session_uuid = e.session_uuid
         WHERE e.id = of_id::bigint
           AND (s.id IS NULL OR decisions.learning_session_stands(s.id));
    ELSIF of_kind = 'blind_check' THEN
        SELECT 'here' INTO now_is
          FROM decisions.blind_checks b
          JOIN decisions.items i ON i.id = b.item_id
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
         WHERE b.id = of_id::bigint
           AND decisions.blind_proof_stands(b.proof)
           AND NOT decisions.holds_left_out_text(o.id)
           AND (coalesce(i.session_id, o.session_id) IS NULL
                OR decisions.learning_session_stands(coalesce(i.session_id, o.session_id)))
           AND (coalesce(i.operator_turn_id, o.operator_turn_id) IS NULL
                OR decisions.learning_turn_stands(coalesce(i.operator_turn_id, o.operator_turn_id)));
    ELSIF of_kind = 'request' THEN
        RETURN CASE WHEN decisions.learning_request_stands(of_id::bigint) THEN 'here' END;
    ELSIF of_kind = 'tool_use' THEN
        SELECT 'here' INTO now_is
          FROM tools.uses u
         WHERE u.id = of_id::bigint
           AND decisions.learning_request_stands(u.request_id);
    END IF;
    RETURN now_is;
END $$;

COMMENT ON FUNCTION decisions.learning_origin_now(text, text) IS
    'The digest of a row an example came from as it is now, or "here" where the kind has no text to compare. NULL: the row is gone, left out, or of a kind nobody has defined.';

CREATE FUNCTION decisions.learning_origin(of_kind text, of_id text)
RETURNS jsonb LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT jsonb_build_object('kind', of_kind, 'id', of_id,
                              'digest', decisions.learning_origin_now(of_kind, of_id))
$$;

COMMENT ON FUNCTION decisions.learning_origin(text, text) IS
    'An origin with its digest, for the statement that reads the text of an example. Both then come from one snapshot, and a text that changes before the example is written is refused.';

CREATE FUNCTION decisions.learning_example_stands(of_example bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.learning_examples e
         WHERE e.id = of_example
           AND (e.session_id IS NULL OR decisions.learning_session_stands(e.session_id))
           AND NOT EXISTS (
                 SELECT 1
                   FROM jsonb_to_recordset(e.origins) AS o (kind text, id text, digest text)
                  CROSS JOIN LATERAL (SELECT decisions.learning_origin_now(o.kind, o.id) AS digest) now
                  WHERE now.digest IS NULL OR now.digest <> coalesce(o.digest, now.digest)))
$$;

COMMENT ON FUNCTION decisions.learning_example_stands(bigint) IS
    'Whether learning may use this example now: its session and every row it was made from are still there, unchanged and not left out.';

CREATE VIEW decisions.learning_evidence AS
SELECT e.id, e.point, e.variant, e.axis, e.item_key, e.group_key, e.session_id, e.decided_at,
       e.available_at, e.features, e.target, e.incumbent, t.ask, e.writer, e.source,
       e.source_version, e.source_key, e.revision, e.created_at, s.role, s.whole_point,
       CASE WHEN e.target_changed THEN greatest(e.available_at, e.created_at)
            ELSE e.available_at END AS known_at,
       e.origins, e.ask_digest
  FROM (SELECT DISTINCT ON (point, variant, axis, item_key, source, source_version, source_key) x.*,
               bool_or(x.target <> x.last_target) OVER same_evidence AS target_changed
          FROM (SELECT y.*,
                       last_value(y.target) OVER (
                           PARTITION BY point, variant, axis, item_key, source, source_version, source_key
                           ORDER BY revision
                           ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS last_target
                  FROM decisions.learning_examples y) x
        WINDOW same_evidence AS (
                   PARTITION BY point, variant, axis, item_key, source, source_version, source_key)
         ORDER BY point, variant, axis, item_key, source, source_version, source_key, revision DESC) e
  JOIN LATERAL (
        SELECT l.role, l.version, l.writer, l.whole_point
          FROM decisions.learning_sources l
         WHERE l.point = e.point AND l.source = e.source AND l.axis IN (e.axis, '*')
         ORDER BY l.axis = '*'
         LIMIT 1) s ON s.writer = e.writer AND s.version = e.source_version
  LEFT JOIN decisions.learning_texts t ON t.example_id = e.id AND t.expires_at > now()
 WHERE NOT e.withdrawn AND s.role <> 'review';

COMMENT ON VIEW decisions.learning_evidence IS
    'The examples that count now: the newest revision of each piece of evidence, not withdrawn, from a source that decisions.learning_sources allows for that writer and version. known_at is when its target could first be used: a target that was corrected later is known from the correction on. ask is NULL once its text is erased. Whether an example still stands is asked with decisions.learning_example_stands.';

CREATE FUNCTION decisions.learning_artifact_stands(of_artifact bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH made AS MATERIALIZED (
        SELECT r.point, r.variant, r.axis, r.train_ids || r.calibration_ids AS ids
          FROM decisions.learning_runs r
         WHERE r.artifact_id = of_artifact
         ORDER BY r.id
         LIMIT 1
    ), counted AS MATERIALIZED (
        SELECT e.id
          FROM made
          JOIN decisions.learning_evidence e USING (point, variant, axis)
         WHERE e.role = 'fit'
    )
    SELECT coalesce(bool_and(counted.id IS NOT NULL
                             AND decisions.learning_example_stands(counted.id)), false)
      FROM made
     CROSS JOIN LATERAL unnest(made.ids) AS used (id)
      LEFT JOIN counted ON counted.id = used.id
$$;

COMMENT ON FUNCTION decisions.learning_artifact_stands(bigint) IS
    'Whether a fitted model may be used: every example it was trained or calibrated on still counts and still stands. False for a model whose run is not known. Asked whenever a model is put in force, by whomever, and whenever a machine loads it.';

CREATE FUNCTION decisions.learning_proof_changed(of_artifact bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM (SELECT r.test_ids FROM decisions.learning_runs r
                 WHERE r.artifact_id = of_artifact ORDER BY r.id LIMIT 1) made
         CROSS JOIN LATERAL unnest(made.test_ids) AS tested (id)
          JOIN decisions.learning_examples was ON was.id = tested.id
         CROSS JOIN LATERAL (
               SELECT n.withdrawn, n.target
                 FROM decisions.learning_examples n
                WHERE (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
                    = (was.point, was.variant, was.axis, was.item_key, was.source, was.source_version, was.source_key)
                ORDER BY n.revision DESC
                LIMIT 1) now_is
         WHERE now_is.withdrawn OR now_is.target <> was.target)
$$;

COMMENT ON FUNCTION decisions.learning_proof_changed(bigint) IS
    'Whether a right answer of the test that let this model in was corrected or withdrawn since. The model is then tested again, and goes if it does not pass.';

CREATE INDEX IF NOT EXISTS idx_attempt_answers_artifact
    ON decisions.attempt_answers (artifact_id) WHERE artifact_id IS NOT NULL;

CREATE OR REPLACE FUNCTION decisions.learning_call(
    of_point text, of_variant text, of_axis text, of_item text, decided timestamptz, whole boolean)
RETURNS jsonb LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT jsonb_build_object(
               'state', coalesce(nullif(n.state, '{}'), r.state)
                        || CASE WHEN n.features = '{}' THEN '{}'
                                ELSE jsonb_build_object('_learning', coalesce(asked.numbers, '{}')) END,
               'questions', asked.questions,
               'question_key', i.question_key)
      FROM decisions.items i
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      JOIN decisions.snapshots n ON n.opportunity_id = o.id
      JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
      JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
     CROSS JOIN LATERAL (
           SELECT jsonb_object_agg(q.key, q.value) AS questions,
                  jsonb_object_agg(q.key, n.features -> q.key)
                      FILTER (WHERE n.features ? q.key) AS numbers
             FROM jsonb_each(r.questions) q
            WHERE whole OR q.key = i.question_key
               OR decisions.learning_axis(q.key) <> i.axis) asked
     WHERE i.item_key = of_item AND i.axis = of_axis
       AND o.point = of_point AND o.variant = of_variant
       AND r.questions ? i.question_key
       AND coalesce(nullif(n.state, '{}'), nullif(r.state, '{}')) IS NOT NULL
       AND jsonb_typeof(coalesce(nullif(n.state, '{}'), r.state)) = 'object'
       AND NOT decisions.holds_left_out_text(o.id)
       AND NOT EXISTS (
             SELECT 1
               FROM (SELECT o.session_id, o.operator_turn_id
                     UNION
                     SELECT other.session_id, other.operator_turn_id
                       FROM decisions.items other WHERE other.opportunity_id = o.id) of_call
              WHERE (of_call.session_id IS NOT NULL
                     AND NOT decisions.learning_session_stands(of_call.session_id))
                 OR (of_call.operator_turn_id IS NOT NULL
                     AND NOT decisions.learning_turn_stands(of_call.operator_turn_id)))
     ORDER BY abs(extract(epoch FROM o.first_asked_at - decided)), a.asked_at DESC, a.id
     LIMIT 1
$$;
