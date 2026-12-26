-- #718: mike's own copies of a turn do not keep its text once the turn is left out or gone.
--
-- A decision keeps the facts it was made from, so that it can be looked at, checked and compared. For a
-- session or turn that eval.population_exclusions leaves out, or that is no longer there, only the text
-- goes: facts, questions, request, raw answer and numbers. What was asked, answered and done stays, with
-- the hash of the facts.
--
-- Only rows written from here on are on loan. Those from before keep what they have, and learning does not
-- read them once their turn is left out. The turn itself is not touched: this is about copies.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.records
    ADD COLUMN text_on_loan      boolean,
    ADD COLUMN text_withdrawn_at timestamptz;
ALTER TABLE decisions.records ALTER COLUMN text_on_loan SET DEFAULT true;

COMMENT ON COLUMN decisions.records.text_on_loan IS
    'True: the text of this row goes when its session or turn is left out or gone. NULL: written before that rule, and never emptied.';
COMMENT ON COLUMN decisions.records.text_withdrawn_at IS
    'When state, request_body, response_raw, facts and the wording of the questions were emptied. NULL: never.';

CREATE INDEX idx_decision_records_on_loan ON decisions.records (session_id, operator_turn_id, created_at, id)
    WHERE text_on_loan AND text_withdrawn_at IS NULL;

ALTER TABLE decisions.snapshots ADD COLUMN text_withdrawn_at timestamptz;

COMMENT ON COLUMN decisions.snapshots.text_withdrawn_at IS
    'When state, questions and features were emptied because the session or turn was left out or gone. NULL: never, or the same facts were asked about again since.';
COMMENT ON TABLE decisions.snapshots IS
    'The facts one decision was made from. state_hash, sources, missing and cut are written once and stay. state, questions and features can be withdrawn: decisions.withdraw_texts().';

CREATE INDEX idx_decision_items_session ON decisions.items (session_id, operator_turn_id)
    WHERE session_id IS NOT NULL;

CREATE FUNCTION decisions.withdraw_texts_of(opportunities uuid[], records bigint[])
RETURNS bigint LANGUAGE sql AS $$
    WITH snapshots AS (
        UPDATE decisions.snapshots n
           SET state = NULL, questions = NULL, features = '{}', text_withdrawn_at = now()
         WHERE n.opportunity_id = ANY(opportunities)
           AND (n.state IS NOT NULL OR n.questions IS NOT NULL OR n.features <> '{}')
        RETURNING 1
    ), emptied AS (
        UPDATE decisions.records r
           SET state = '{}', request_body = '{}', response_raw = NULL, facts = NULL,
               questions = coalesce(
                   (SELECT jsonb_object_agg(q.key, jsonb_build_object('type', q.value -> 'type'))
                      FROM jsonb_each(CASE jsonb_typeof(r.questions) WHEN 'object' THEN r.questions END) q),
                   '{}'),
               text_withdrawn_at = now()
         WHERE r.text_on_loan AND r.text_withdrawn_at IS NULL
           AND (r.id = ANY(records)
                OR r.id IN (SELECT a.record_id FROM decisions.attempts a
                             WHERE a.opportunity_id = ANY(opportunities)))
        RETURNING 1
    )
    SELECT (SELECT count(*) FROM snapshots) + (SELECT count(*) FROM emptied)
$$;

COMMENT ON FUNCTION decisions.withdraw_texts_of(uuid[], bigint[]) IS
    'Empties the text of these decisions and returns how many rows had some. Who was asked, the answers, what was done and the hash of the facts stay. A record from before the loan is left as it is.';

CREATE FUNCTION decisions.made_from_left_out(decided uuid[])
RETURNS SETOF uuid LANGUAGE sql STABLE AS $$
    WITH left_out AS MATERIALIZED (
        SELECT x.session_id, x.operator_turn_id AS turn_id
          FROM eval.population_exclusions x
         WHERE x.withdrawn_at IS NULL
    ), these AS MATERIALIZED (
        SELECT o.id, o.first_asked_at < now() - interval '1 day' AS is_settled
          FROM unnest(decided) AS d(id) JOIN decisions.opportunities o ON o.id = d.id
    ), read AS MATERIALIZED (
        SELECT DISTINCT o.id, o.is_settled, v.session_id, v.operator_turn_id
          FROM these o
         CROSS JOIN LATERAL (
               SELECT t.session_id, t.operator_turn_id
                 FROM decisions.turns_read_v t WHERE t.opportunity_id = o.id OFFSET 0) v
    ), named AS MATERIALIZED (
        SELECT o.id, CASE src.kind WHEN 'session' THEN 'whole_session' ELSE src.kind END AS kind,
               src.id AS of
          FROM these o
          JOIN decisions.snapshots p ON p.opportunity_id = o.id AND p.sources <> '[]'
         CROSS JOIN LATERAL jsonb_to_recordset(p.sources) AS src (kind text, id text)
         WHERE src.kind <> 'turn'
        UNION
        SELECT o.id, m.found[1], m.found[2]
          FROM these o
          JOIN decisions.items i ON i.opportunity_id = o.id
         CROSS JOIN LATERAL regexp_matches(
               i.item_key, '\m(session|turn|request|tool_use|lesson|thread):([0-9]+)', 'g') AS m (found)
        UNION
        SELECT o.id, shown.kind, shown.of
          FROM these o
          JOIN decisions.items i ON i.opportunity_id = o.id
          JOIN memory.supplied_items s
            ON s.id = substring(i.item_key FROM '^supplied_item:([0-9]{1,18})')::bigint
         CROSS JOIN LATERAL (
               VALUES ('lesson', s.lesson_id::text), ('thread', s.thread_id::text)) AS shown (kind, of)
         WHERE shown.of IS NOT NULL
        UNION
        SELECT o.id, 'lesson', drawn_on.lesson_id::text
          FROM these o
          JOIN decisions.snapshots p ON p.opportunity_id = o.id AND p.sources @> '[{"kind": "skill_draft"}]'
         CROSS JOIN LATERAL jsonb_to_recordset(p.sources) AS src (kind text, id text)
          JOIN memory.skill_drafts d
            ON d.id = CASE WHEN src.kind = 'skill_draft' AND src.id ~ '^[0-9]{1,18}$' THEN src.id::bigint END
         CROSS JOIN LATERAL unnest(d.lesson_ids) AS drawn_on (lesson_id)
    ), numbered AS MATERIALIZED (
        SELECT n.id, n.kind, n.of::bigint AS of FROM named n WHERE n.of ~ '^[0-9]{1,18}$'
    ), taken_from AS (
        SELECT r.id, r.session_id, r.operator_turn_id AS turn_id FROM read r
        UNION ALL
        SELECT n.id, n.of, NULL FROM numbered n WHERE n.kind = 'session'
        UNION ALL
        SELECT n.id, t.session_id, t.id
          FROM numbered n JOIN memory.operator_turns t ON t.id = n.of WHERE n.kind = 'turn'
        UNION ALL
        SELECT n.id, r.session_id, r.operator_turn_id
          FROM numbered n JOIN requests.requests r ON r.id = n.of WHERE n.kind = 'request'
        UNION ALL
        SELECT n.id, u.session_id, r.operator_turn_id
          FROM numbered n
          JOIN tools.uses u ON u.id = n.of
          LEFT JOIN requests.requests r ON r.id = u.request_id
         WHERE n.kind = 'tool_use'
        UNION ALL
        SELECT n.id, coalesce(l.session_id, t.session_id), l.source_turn_id
          FROM numbered n
          JOIN memory.lessons l ON l.id = n.of
          LEFT JOIN memory.operator_turns t ON t.id = l.source_turn_id
         WHERE n.kind = 'lesson'
        UNION ALL
        SELECT n.id, party.session_id, NULL
          FROM (SELECT m.id, m.of::uuid AS of FROM named m
                 WHERE m.kind = 'message' AND m.of ~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$') n
          JOIN mailbox.messages m ON m.message_uuid = n.of
         CROSS JOIN LATERAL (VALUES (m.from_session_id), (m.to_session_id)) AS party (session_id)
    )
    SELECT f.id FROM taken_from f JOIN left_out o
        ON o.session_id = f.session_id AND (o.turn_id IS NULL OR o.turn_id = f.turn_id)
    UNION
    SELECT n.id FROM numbered n JOIN left_out o ON o.session_id = n.of WHERE n.kind = 'whole_session'
    UNION
    SELECT n.id
      FROM numbered n
      JOIN work.thread_sessions wrote ON wrote.thread_id = n.of
      JOIN sessions.sessions w ON w.session_uuid = wrote.session_uuid
      JOIN left_out o ON o.session_id = w.id
     WHERE n.kind = 'thread'
    UNION
    SELECT r.id FROM read r
     WHERE r.is_settled AND r.operator_turn_id > 0
       AND NOT EXISTS (SELECT 1 FROM memory.operator_turns here WHERE here.id = r.operator_turn_id)
    UNION
    SELECT r.id FROM read r
     WHERE r.is_settled AND r.session_id > 0
       AND NOT EXISTS (SELECT 1 FROM sessions.sessions here WHERE here.id = r.session_id)
$$;

-- OFFSET 0 makes the view look up one decision at a time. Without it a single decision reads every decision
-- there is: 245 ms instead of 0.2 ms at 300,000. All of them together then take 7 s instead of 2.5 s.
COMMENT ON FUNCTION decisions.made_from_left_out(uuid[]) IS
    'Which of these decisions hold text of a session or turn that is left out now, or that has been gone for a day. Which turns a decision read is said by decisions.turns_read_v. A session, request, tool use, lesson or mail named in decisions.snapshots.sources or in an item key counts by the session and turn it comes from, and a supplied item by its lesson or thread. A session named in sources stands for all of its text, so any left-out turn of it counts; one in an item key only says what the decision is about. A skill draft counts by the lessons it was written from. A thread counts when anything of a session that wrote to it is left out, also a single turn: its text is carried on from all its writers, and its entries do not say which turn they come from.';

CREATE OR REPLACE FUNCTION decisions.holds_left_out_text(opportunity uuid)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM decisions.made_from_left_out(ARRAY[opportunity]))
$$;

COMMENT ON FUNCTION decisions.holds_left_out_text(uuid) IS
    'decisions.made_from_left_out for one decision. Ask before its text is shown, copied, replayed or learned from.';

CREATE FUNCTION decisions.withdraw_texts()
RETURNS bigint LANGUAGE sql AS $$
    WITH kept AS (
        SELECT n.opportunity_id
          FROM decisions.snapshots n
         WHERE n.state IS NOT NULL OR n.questions IS NOT NULL OR n.features <> '{}'
        UNION
        SELECT a.opportunity_id
          FROM decisions.records r JOIN decisions.attempts a ON a.record_id = r.id
         WHERE r.text_on_loan AND r.text_withdrawn_at IS NULL
    ), sessions_out AS MATERIALIZED (
        SELECT x.session_id, min(CASE WHEN x.operator_turn_id IS NULL THEN '-infinity'
                                      ELSE coalesce(t.created_at, '-infinity') END) AS at
          FROM eval.population_exclusions x
          LEFT JOIN memory.operator_turns t ON t.id = x.operator_turn_id
         WHERE x.withdrawn_at IS NULL
         GROUP BY x.session_id
    ), on_loan AS MATERIALIZED (
        SELECT r.id, coalesce(r.session_id, t.session_id) AS session_id, r.operator_turn_id,
               r.created_at AS at, r.session_id AS given_session, t.id AS turn_here
          FROM decisions.records r
          LEFT JOIN memory.operator_turns t ON t.id = r.operator_turn_id
         WHERE r.text_on_loan AND r.text_withdrawn_at IS NULL
           AND (r.session_id IS NOT NULL OR r.operator_turn_id IS NOT NULL)
           AND NOT EXISTS (SELECT 1 FROM decisions.attempts a WHERE a.record_id = r.id)
    ), recorded AS (
        SELECT r.id FROM on_loan r JOIN sessions_out o ON o.session_id = r.session_id AND o.at <= r.at
        UNION
        SELECT r.id FROM on_loan r
         WHERE r.at < now() - interval '1 day' AND r.operator_turn_id > 0 AND r.turn_here IS NULL
        UNION
        SELECT r.id FROM on_loan r
         WHERE r.at < now() - interval '1 day' AND r.given_session > 0
           AND NOT EXISTS (SELECT 1 FROM sessions.sessions here WHERE here.id = r.given_session)
    )
    SELECT decisions.withdraw_texts_of(
               ARRAY(SELECT decisions.made_from_left_out(ARRAY(SELECT opportunity_id FROM kept))),
               ARRAY(SELECT id FROM recorded))
$$;

COMMENT ON FUNCTION decisions.withdraw_texts() IS
    'Empties the text of every decision that decisions.made_from_left_out finds, and of records without a captured decision. Which turns those read is not known, so any made in the session from the left-out turn on counts. Run before learning reads anything.';
