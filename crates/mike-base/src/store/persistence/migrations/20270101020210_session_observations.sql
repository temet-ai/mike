-- #718: a session can say what a turn shows about a decision, for any decision point, without new code.
--
-- A session writes a note of kind 'decision_observations' in its own notebook. Each observation names a decision
-- and the exact turn that shows the answer. Anyone who can write a note can write one, so a note is only a pointer
-- to evidence: it may train a model, it never counts as a fair sample and it proves nothing in a live comparison.
--
-- decisions.session_observations gives the observations that hold up now. Whatever is malformed, withdrawn, left
-- out of learning or about another session's work is absent. It says nothing about notes that contradict each
-- other or about stronger evidence for the same decision. The collector settles both.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
SELECT DISTINCT s.point, '*', 'session_observation_v1', 1, 'session', 'fit',
       'A session read a finished turn and noted which answer to this decision it shows. The note names the decision and the turn, and the turn is the one the decision was about or a later one of the same session.',
       'A session''s reading of a turn, so it can be wrong, and sessions choose which decisions they read. It may train a model and proves nothing.',
       false
  FROM decisions.learning_sources s;

CREATE FUNCTION decisions.stated_observations(given jsonb)
RETURNS TABLE (item_id bigint, turn_id bigint, basis text, target text)
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    WITH entries AS (
        SELECT e.value AS entry, count(*) OVER (PARTITION BY e.value -> 'item_id') AS times
          FROM jsonb_array_elements(
                   CASE WHEN jsonb_typeof(given) = 'object' THEN
                   CASE WHEN given - ARRAY['version', 'question', 'observations'] = '{}'
                         AND given -> 'version' = '1'
                         AND jsonb_typeof(given -> 'question') = 'string'
                         AND given ->> 'question' ~ '\S'
                         AND char_length(given ->> 'question') <= 240
                         AND jsonb_typeof(given -> 'observations') = 'array' THEN
                   CASE WHEN jsonb_array_length(given -> 'observations') BETWEEN 1 AND 100
                        THEN given -> 'observations' END END END) AS e
    )
    SELECT CASE WHEN n.entry ->> 'item_id' ~ '^[1-9][0-9]{0,17}$' THEN (n.entry ->> 'item_id')::bigint END,
           CASE WHEN n.entry ->> 'turn_id' ~ '^[1-9][0-9]{0,17}$' THEN (n.entry ->> 'turn_id')::bigint END,
           n.entry ->> 'basis',
           n.entry ->> 'target'
      FROM entries n
     WHERE CASE WHEN jsonb_typeof(n.entry) = 'object' THEN
                n.entry - ARRAY['item_id', 'turn_id', 'basis', 'target', 'reason', 'facts'] = '{}'
            AND (NOT n.entry ? 'item_id'
                 OR (jsonb_typeof(n.entry -> 'item_id') = 'number'
                     AND n.entry ->> 'item_id' ~ '^[1-9][0-9]{0,17}$'
                     AND n.times = 1))
            AND jsonb_typeof(n.entry -> 'turn_id') = 'number'
            AND n.entry ->> 'turn_id' ~ '^[1-9][0-9]{0,17}$'
            AND n.entry -> 'basis' IN ('"prompt"', '"closing"')
            AND jsonb_typeof(n.entry -> 'target') IN ('string', 'null')
            AND jsonb_typeof(n.entry -> 'reason') = 'string'
            AND n.entry ->> 'reason' ~ '\S'
            AND char_length(n.entry ->> 'reason') <= 512
            AND (NOT n.entry ? 'facts'
                 OR (jsonb_typeof(n.entry -> 'facts') = 'object'
                     AND NOT jsonb_path_exists(
                             n.entry -> 'facts',
                             'strict $.* ? (@.type() == "object" || @.type() == "array")')))
           ELSE false END
$$;

COMMENT ON FUNCTION decisions.stated_observations(jsonb) IS
    'The well-formed observations in the data of a decision_observations note. A fault in the envelope gives no rows, a fault in one observation leaves that one out, and a decision named twice in one note is left out altogether. An observation that names no decision has no item_id, and one that abstains has no target. Whether the decision, the turn and the answer exist is checked in decisions.session_observations.';

CREATE FUNCTION decisions.session_note_digest(of_note bigint)
RETURNS text LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT decisions.learning_text_digest(jsonb_build_array(
               n.note_uuid, n.session_id, n.kind, n.status, n.tags, n.title, n.body, n.data,
               extract(epoch FROM n.created_at), extract(epoch FROM n.updated_at))::text)
      FROM workspace.session_notes n
     WHERE n.id = of_note
       AND n.kind = 'decision_observations'
       AND n.status = 'done'
       AND n.tags @> ARRAY['decision-evidence']
       AND decisions.learning_unknown_turn_stands(n.session_id)
$$;

COMMENT ON FUNCTION decisions.session_note_digest(bigint) IS
    'SHA-256 of a decision_observations note as it is now, its author, status and times included, so that any edit changes it. NULL: the note is gone, not done, of another kind, or its author''s session is left out of learning in whole or in part, because a note does not say which turn wrote it.';

CREATE OR REPLACE FUNCTION decisions.learning_origin_now(of_kind text, of_id text)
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
    ELSIF of_kind = 'session_note' THEN
        RETURN decisions.session_note_digest(of_id::bigint);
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

CREATE VIEW decisions.session_observations AS
WITH notes AS MATERIALIZED (
    SELECT n.id, n.session_id, n.updated_at, n.data, decisions.session_note_digest(n.id) AS digest
      FROM workspace.session_notes n
     WHERE n.tags @> ARRAY['decision-evidence']
), stated AS MATERIALIZED (
    SELECT n.id AS note_id, n.session_id AS author_id, n.updated_at, n.digest,
           o.item_id, o.turn_id, o.basis, o.target
      FROM notes n
     CROSS JOIN LATERAL decisions.stated_observations(n.data) o
     WHERE n.digest IS NOT NULL
       AND o.item_id IS NOT NULL
       AND o.target <> 'unsure'
), past AS MATERIALIZED (
    SELECT DISTINCT h.item_id, h.turn_id
      FROM decisions.past_lesson_holds h
     WHERE h.turn_id IS NOT NULL AND h.item_id IN (SELECT s.item_id FROM stated s)
), decided AS MATERIALIZED (
    SELECT i.id AS item_id, o.id AS opportunity_id, o.point, i.axis, o.first_asked_at, i.target_type, i.options,
           named.turn_id, asked.operator_turn_id AS request_turn_id, asked.session_id AS request_session_id,
           coalesce(i.session_id, own.session_id, o.session_id, turn.session_id, asked.session_id) AS session_id
      FROM (SELECT DISTINCT item_id FROM stated) s
      JOIN decisions.items i ON i.id = s.item_id AND i.left_out_by IS NULL
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.eligibility = 'eligible' AND o.mode = 'on'
     CROSS JOIN LATERAL (SELECT coalesce(i.operator_turn_id, o.operator_turn_id) AS turn_id) named
      LEFT JOIN memory.operator_turns own ON own.id = i.operator_turn_id
      LEFT JOIN memory.operator_turns turn ON turn.id = named.turn_id
      LEFT JOIN requests.requests asked ON asked.id = coalesce(i.request_id, o.request_id)
     -- A decision filled in from its record counts only where its own words lead to its turn.
     WHERE (o.origin = 'live' OR i.id IN (SELECT p.item_id FROM past p))
       AND EXISTS (SELECT 1 FROM decisions.attempts a WHERE a.opportunity_id = o.id AND a.role = 'active')
       AND EXISTS (SELECT 1 FROM decisions.learning_sources l
                    WHERE l.point = o.point AND l.source = 'session_observation_v1' AND l.role = 'fit')
), left_out AS MATERIALIZED (
    SELECT decisions.made_from_left_out(ARRAY(SELECT DISTINCT opportunity_id FROM decided)) AS opportunity_id
), linked AS MATERIALIZED (
    SELECT d.item_id, d.turn_id FROM decided d WHERE d.turn_id IS NOT NULL
    UNION
    SELECT d.item_id, d.request_turn_id FROM decided d WHERE d.request_turn_id IS NOT NULL
    UNION
    -- Where decisions.lesson_holds takes its turn from.
    SELECT d.item_id, r.operator_turn_id
      FROM decided d
      JOIN decisions.attempts a ON a.opportunity_id = d.opportunity_id AND a.role = 'active'
      JOIN decisions.attempt_requests q ON q.attempt_id = a.id
      JOIN requests.requests r ON r.id = q.request_id
     WHERE r.operator_turn_id IS NOT NULL
    UNION
    SELECT d.item_id, r.operator_turn_id
      FROM decided d
      JOIN decisions.effects e ON e.item_id = d.item_id AND e.status = 'delivered'
                              AND e.receipt ~ '^supplied_item:[0-9]{1,18}$'
      JOIN memory.supplied_items g ON g.id = CASE WHEN e.receipt ~ '^supplied_item:[0-9]{1,18}$'
                                                  THEN split_part(e.receipt, ':', 2)::bigint END
                                  AND g.decision_attempt = e.attempt_id
      JOIN requests.requests r ON r.id = g.request_id
     WHERE r.operator_turn_id IS NOT NULL
    UNION
    SELECT p.item_id, p.turn_id FROM past p
), linked_until AS MATERIALIZED (
    SELECT l.item_id, max(r.created_at) AS began_at
      FROM linked l
      JOIN memory.operator_turns t ON t.id = l.turn_id
      JOIN requests.requests r ON r.id = t.start_request_id
     GROUP BY l.item_id
), mismatched AS MATERIALIZED (
    SELECT d.item_id FROM decided d WHERE d.request_session_id <> d.session_id
    UNION
    SELECT l.item_id
      FROM linked l
      JOIN decided d ON d.item_id = l.item_id
      LEFT JOIN memory.operator_turns t ON t.id = l.turn_id AND t.session_id = d.session_id
     WHERE t.id IS NULL OR NOT decisions.learning_turn_stands(t.id)
), cited AS MATERIALIZED (
    SELECT t.id AS turn_id, t.session_id, t.closed_at, t.user_prompt, first.created_at AS began_at,
           least(t.closed_at, coalesce(last.completed_at, last.created_at)) AS worked_until
      FROM (SELECT DISTINCT turn_id FROM stated) s
      JOIN memory.operator_turns t ON t.id = s.turn_id AND t.closed_at IS NOT NULL
      JOIN requests.requests first ON first.id = t.start_request_id AND first.claude_code_agent_id IS NULL
      JOIN requests.requests last ON last.id = t.end_request_id
     WHERE decisions.learning_turn_stands(t.id)
), said AS MATERIALIZED (
    SELECT 'prompt' AS basis, c.turn_id, c.user_prompt AS words
      FROM cited c
     WHERE c.turn_id IN (SELECT s.turn_id FROM stated s WHERE s.basis = 'prompt')
       AND decisions.is_typed_by_the_operator(c.turn_id)
    UNION ALL
    SELECT 'closing', a.turn_id, a.answer
      FROM memory.turn_answers(ARRAY(
               SELECT c.turn_id FROM cited c
                WHERE c.turn_id IN (SELECT s.turn_id FROM stated s WHERE s.basis = 'closing'))) a
)
SELECT s.note_id, s.item_id, s.turn_id, s.basis, s.target,
       s.digest AS note_digest,
       decisions.learning_text_digest(w.words) AS citation_digest,
       s.updated_at AS available_at
  FROM stated s
  JOIN decided d ON d.item_id = s.item_id
  JOIN cited c ON c.turn_id = s.turn_id AND c.session_id = d.session_id
  JOIN said w ON w.turn_id = s.turn_id AND w.basis = s.basis AND w.words ~ '\S'
  JOIN sessions.sessions author ON author.id = s.author_id
  JOIN sessions.sessions subject ON subject.id = d.session_id
  LEFT JOIN linked_until u ON u.item_id = d.item_id
 WHERE s.updated_at >= c.closed_at
   AND s.updated_at >= d.first_asked_at
   AND CASE d.target_type
            WHEN 'yes_no' THEN s.target IN ('true', 'false')
            WHEN 'choice' THEN jsonb_typeof(d.options) = 'array' AND d.options ? s.target
            ELSE false END
   -- Sessions that belong to no known project all share one project row, which makes them strangers.
   AND (author.id = subject.id
        OR (author.project_id = subject.project_id AND author.project_id <> projects.sentinel_id()))
   AND NOT EXISTS (SELECT 1 FROM left_out x WHERE x.opportunity_id = d.opportunity_id)
   AND NOT EXISTS (SELECT 1 FROM mismatched x WHERE x.item_id = d.item_id)
   -- A reaction requires the operator's unambiguous next message.
   AND CASE WHEN d.point = 'turn_judge' AND d.axis IN ('reaction', 'finds_fault')
       THEN s.basis = 'prompt'
            AND EXISTS (
                    SELECT 1
                      FROM memory.turn_facts f
                     WHERE f.operator_turn_id = d.turn_id AND f.next_genuine_turn_id = c.turn_id
                       AND NOT EXISTS (
                               SELECT 1 FROM memory.turn_facts also
                                WHERE also.session_id = f.session_id
                                  AND also.next_genuine_turn_id = f.next_genuine_turn_id
                                  AND also.operator_turn_id <> f.operator_turn_id))
       ELSE EXISTS (SELECT 1 FROM linked l WHERE l.item_id = d.item_id AND l.turn_id = c.turn_id)
        OR c.began_at > greatest(d.first_asked_at, u.began_at)
        -- Nothing names the turn. A turn stays open long after its last reply, and a decision about a prompt comes
        -- just before the first request of its turn, so the ask must fall while this turn was still working and
        -- no other turn may start up to five seconds after it.
        OR (u.item_id IS NULL
            AND d.first_asked_at BETWEEN c.began_at AND c.worked_until
            AND NOT EXISTS (
                    SELECT 1
                      FROM memory.operator_turns other
                      JOIN requests.requests r ON r.id = other.start_request_id
                     WHERE other.session_id = c.session_id AND other.id <> c.turn_id
                       AND r.created_at > c.began_at
                       AND r.created_at <= d.first_asked_at + interval '5 seconds'))
       END
   -- An edited turn invalidates this reading before comparing it with newer notes.
   AND NOT EXISTS (
       SELECT 1 FROM decisions.learning_examples old
        WHERE old.source = 'session_observation_v1' AND old.source_key = 'item:' || s.item_id
          AND old.origins @> jsonb_build_array(jsonb_build_object(
                 'kind', 'session_note', 'id', s.note_id::text, 'digest', s.digest))
          AND NOT old.origins @> jsonb_build_array(jsonb_build_object(
                 'kind', CASE s.basis WHEN 'prompt' THEN 'turn' ELSE 'turn_answer' END,
                 'id', c.turn_id::text, 'digest', decisions.learning_text_digest(w.words)))
   );

COMMENT ON VIEW decisions.session_observations IS
    'What sessions noted about decisions, as far as it holds up now. One row for each observation in a done decision_observations note whose decision was really asked and offered that answer (of the decisions filled in from old records, only those in decisions.past_lesson_holds), and whose cited turn is closed, still has the cited words and belongs to the decision: the turn it was about, or a later one of the same session. The author works in the same project, and nothing involved is left out of learning. citation_digest is the digest of origin turn (basis prompt) or turn_answer (basis closing). Notes may contradict each other or stronger evidence: the collector settles that.';
