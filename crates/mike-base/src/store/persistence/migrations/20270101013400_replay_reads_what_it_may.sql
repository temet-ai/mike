-- #718: three commands took stored text and used it again without asking whether it may still be used.
-- `mike decisions replay` sent it to the model again, `mike eval run` sent past turns and whole sessions to
-- a provider, and `mike decisions export` wrote every state, question and answer to a file. These functions
-- say what all three may take. The rule is the one of decisions.learning_session_stands, and stricter: each
-- of them also takes the turns around the one it is about, so one turn that is left out keeps the whole
-- session out.
--
-- decisions.labels leaves out the answers that import-replay brought in. Those records name no session, so
-- nothing can show whose text was judged, and no rate may rest on them. The records stay as they are.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION decisions.replay_may_read_session(of_session bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT decisions.learning_session_stands(of_session)
       AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                        WHERE x.session_id = of_session AND x.withdrawn_at IS NULL)
$$;

COMMENT ON FUNCTION decisions.replay_may_read_session(bigint) IS
    'Whether mike decisions replay, mike decisions export and mike eval run may take text of this session: it is still there, and eval.population_exclusions leaves out neither it nor any of its turns. False for NULL.';

CREATE FUNCTION decisions.replay_sessions_of(records bigint[])
RETURNS TABLE (record_id bigint, session_id bigint) LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT r.id, r.session_id
      FROM decisions.records r
     WHERE r.id = ANY(records) AND r.session_id IS NOT NULL
    UNION
    SELECT r.id, t.session_id
      FROM decisions.records r
      LEFT JOIN memory.operator_turns t ON t.id = r.operator_turn_id
     WHERE r.id = ANY(records) AND r.operator_turn_id IS NOT NULL
    UNION
    SELECT r.id, q.session_id
      FROM decisions.records r
      LEFT JOIN requests.requests q ON q.id = r.request_id
     WHERE r.id = ANY(records) AND r.request_id IS NOT NULL
    UNION
    SELECT r.id, side.session_id
      FROM decisions.records r
     CROSS JOIN LATERAL (
           SELECT both_ends.session_id
             FROM mailbox.messages m
            CROSS JOIN LATERAL (VALUES (m.from_session_id), (m.to_session_id)) AS both_ends (session_id)
            WHERE m.message_uuid = r.message_uuid
           UNION ALL
           SELECT n.session_id FROM workspace.session_notes n WHERE n.note_uuid = r.message_uuid
           UNION ALL
           SELECT NULL
            WHERE NOT EXISTS (SELECT 1 FROM mailbox.messages m WHERE m.message_uuid = r.message_uuid)
              AND NOT EXISTS (SELECT 1 FROM workspace.session_notes n WHERE n.note_uuid = r.message_uuid)
           ) side
     WHERE r.id = ANY(records) AND r.message_uuid IS NOT NULL
    UNION
    SELECT a.record_id, v.session_id
      FROM decisions.attempts a
     CROSS JOIN LATERAL (
           SELECT t.session_id, t.operator_turn_id
             FROM decisions.turns_read_v t WHERE t.opportunity_id = a.opportunity_id OFFSET 0) v
     WHERE a.record_id = ANY(records) AND num_nonnulls(v.session_id, v.operator_turn_id) > 0
$$;

-- OFFSET 0 makes the view look up one decision at a time. Without it each call reads every decision there is.

COMMENT ON FUNCTION decisions.replay_sessions_of(bigint[]) IS
    'Every session these stored decisions have text from: through their session, turn, request, the mail or note they name, and every turn in decisions.turns_read_v. A NULL session: one of these is gone, or a mail whose sender is not known.';

CREATE FUNCTION decisions.its_text_is_from(point text)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN $1 IN ('commit_message', 'correction_classifier', 'diagnostic_phrase', 'directive', 'ended_on',
                    'fleet_commit_message', 'note_gate', 'prod_detect', 'session_judge', 'step_class',
                    'text_origin', 'turn_guard_precheck', 'turn_judge', 'weasel_after')
            THEN 'its_own_session'
        WHEN $1 IN ('label_prelabel', 'lesson_relate', 'lesson_supply', 'probe_session', 'supply_verdict')
            THEN 'its_items' END
$$;

COMMENT ON FUNCTION decisions.its_text_is_from(text) IS
    'How to tell whose words the facts of a decision point hold. its_own_session: only words of the session that the decision names. its_items: also a lesson, card, turn or session from elsewhere, and there is one question for each, so the items name them all. NULL: the facts can hold words from elsewhere that no item names, such as a task, criteria, a rule or a list of candidates. Add a point only when every fact it is given is covered.';

CREATE FUNCTION decisions.knows_whose_text(records bigint[])
RETURNS SETOF bigint LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH these AS MATERIALIZED (
        SELECT r.id, decisions.its_text_is_from(r.point) AS text_is_from, a.opportunity_id,
               num_nonnulls(r.session_id, r.operator_turn_id, r.request_id, r.message_uuid) > 0 AS is_linked
          FROM decisions.records r
          LEFT JOIN decisions.attempts a ON a.record_id = r.id
         WHERE r.id = ANY(records)
    ), named AS (
        SELECT t.id, m.found[2] AS kind, m.found[3]::bigint AS of
          FROM these t
          JOIN decisions.items i ON i.opportunity_id = t.opportunity_id AND i.left_out_by IS NULL
          LEFT JOIN LATERAL regexp_match(
               i.item_key, '(^|/)(lesson|supplied_item|session|turn):([0-9]{1,18})$') AS m (found) ON true
         WHERE t.text_is_from = 'its_items'
    ), all_there AS (
        SELECT n.id
          FROM named n
          LEFT JOIN memory.lessons l ON n.kind = 'lesson' AND l.id = n.of
          LEFT JOIN memory.supplied_items s ON n.kind = 'supplied_item' AND s.id = n.of
          LEFT JOIN sessions.sessions e ON n.kind = 'session' AND e.id = n.of
          LEFT JOIN memory.operator_turns u ON n.kind = 'turn' AND u.id = n.of
         GROUP BY n.id
        HAVING bool_and(coalesce(l.id, s.lesson_id, s.thread_id, e.id, u.id) IS NOT NULL)
    )
    SELECT t.id
      FROM these t
      LEFT JOIN all_there y ON y.id = t.id
      LEFT JOIN decisions.opportunities o ON o.id = t.opportunity_id
      LEFT JOIN decisions.snapshots p ON p.opportunity_id = t.opportunity_id
     WHERE (t.text_is_from = 'its_own_session' AND t.is_linked)
        OR (t.text_is_from = 'its_items' AND y.id IS NOT NULL)
        OR (t.text_is_from IS NULL AND o.origin = 'live' AND p.sources <> '[]')
$$;

COMMENT ON FUNCTION decisions.knows_whose_text(bigint[]) IS
    'Those of the given stored decisions that say whose words their facts hold: by their own session, by items that are all still there, or by a list of sources (decisions.its_text_is_from). A decision from before the sources were noted is not among them when its facts can hold candidates that it does not name.';

CREATE FUNCTION decisions.replay_may_count_records(records bigint[])
RETURNS SETOF bigint LANGUAGE sql STABLE AS $$
    WITH held AS MATERIALIZED (
        SELECT h.record_id, h.session_id FROM decisions.replay_sessions_of(records) h
    ), may AS MATERIALIZED (
        SELECT s.session_id
          FROM (SELECT DISTINCT h.session_id FROM held h WHERE h.session_id IS NOT NULL) s
         WHERE decisions.replay_may_read_session(s.session_id)
    ), judged AS (
        SELECT h.record_id
          FROM held h
          LEFT JOIN may m ON m.session_id = h.session_id
         GROUP BY h.record_id
        HAVING bool_and(m.session_id IS NOT NULL)
    ), answered AS MATERIALIZED (
        SELECT a.record_id, a.opportunity_id FROM decisions.attempts a WHERE a.record_id = ANY(records)
    ), left_out AS MATERIALIZED (
        SELECT a.record_id
          FROM decisions.made_from_left_out(ARRAY(SELECT x.opportunity_id FROM answered x)) AS gone (id)
          JOIN answered a ON a.opportunity_id = gone.id
    )
    SELECT r.id
      FROM judged j
      JOIN decisions.records r ON r.id = j.record_id
     WHERE r.text_withdrawn_at IS NULL
       AND NOT EXISTS (SELECT 1 FROM left_out l WHERE l.record_id = r.id)
$$;

COMMENT ON FUNCTION decisions.replay_may_count_records(bigint[]) IS
    'Those of the given stored decisions that nothing known keeps out: the text was not withdrawn, every session it is from may be read, and decisions.made_from_left_out names nothing it took from elsewhere, such as a lesson or a mail of a session that is left out. That is asked here because the hourly pass withdraws a text only later. A decision that names no session is not among them: nothing shows whose text it is. This is enough for its answers and numbers. For its text ask decisions.replay_may_read_records.';

CREATE FUNCTION decisions.replay_may_read_records(records bigint[])
RETURNS SETOF bigint LANGUAGE sql STABLE AS $$
    SELECT may.id FROM decisions.replay_may_count_records(records) AS may (id)
    INTERSECT
    SELECT known.id FROM decisions.knows_whose_text(records) AS known (id)
$$;

COMMENT ON FUNCTION decisions.replay_may_read_records(bigint[]) IS
    'Those of the given stored decisions whose text may be used again or written to a file: decisions.replay_may_count_records allows them, and decisions.knows_whose_text says that nothing in them can come from somewhere unknown.';

CREATE FUNCTION decisions.replay_may_read_record(of_record bigint)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM decisions.replay_may_read_records(ARRAY[of_record]))
$$;

COMMENT ON FUNCTION decisions.replay_may_read_record(bigint) IS
    'decisions.replay_may_read_records for one stored decision.';

CREATE FUNCTION decisions.why_text_is_held(of_record bigint)
RETURNS text LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN r.text_withdrawn_at IS NOT NULL THEN 'withdrawn'
        WHEN eval.is_excluded(r.session_id, r.operator_turn_id)
          OR EXISTS (SELECT 1 FROM decisions.replay_sessions_of(ARRAY[r.id]) h
                      WHERE eval.is_excluded(h.session_id, NULL))
          OR EXISTS (SELECT 1 FROM requests.requests q
                      WHERE q.id = r.request_id AND eval.is_excluded(q.session_id, q.operator_turn_id))
          OR EXISTS (SELECT 1 FROM decisions.made_from_left_out(ARRAY[a.opportunity_id])) THEN 'left_out'
        WHEN o.origin IS DISTINCT FROM 'live'
         AND NOT EXISTS (SELECT 1 FROM decisions.knows_whose_text(ARRAY[r.id])) THEN 'sources_not_known'
        END
      FROM decisions.records r
      LEFT JOIN decisions.attempts a ON a.record_id = r.id
      LEFT JOIN decisions.opportunities o ON o.id = a.opportunity_id
     WHERE r.id = of_record
$$;

COMMENT ON FUNCTION decisions.why_text_is_held(bigint) IS
    'Why the Decisions page does not show the text of a stored decision, or NULL when it does. withdrawn: the text was emptied. left_out: it is from a session or turn that is left out. sources_not_known: an older decision that does not say whose words it holds. Its answers, times and results are shown all the same.';

CREATE OR REPLACE VIEW decisions.labels AS
SELECT o.record_id, r.point, r.created_at AS decided_at, o.label = 'right' AS is_right,
       o.label_source, o.writer,
       o.writer NOT IN ('jev', 'our_model', 'mixed', 'unknown') AS not_by_jev,
       coalesce(w.whole_point, true) AS whole_point,
       CASE o.writer
           WHEN 'operator' THEN 0
           WHEN 'git' THEN 1 WHEN 'session' THEN 1 WHEN 'code' THEN 1
           WHEN 'claude' THEN 2
           WHEN 'jev' THEN 4
           WHEN 'silence' THEN 5
           WHEN 'our_model' THEN 6
           ELSE 3
       END AS writer_rank,
       o.labelled_at
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id
  LEFT JOIN decisions.label_writers w ON w.label_source = o.label_source
 WHERE r.mode <> 'replay'
   AND NOT EXISTS (SELECT 1 FROM decisions.retired_labels gone
                    WHERE gone.point = r.point AND gone.label_source = o.label_source)
   AND NOT (r.point IN ('turn_judge', 'correction_classifier', 'session_judge', 'directive',
                        'prod_detect')
            AND sessions.a_program_drives(r.session_id));

COMMENT ON VIEW decisions.labels IS
    'The labels of every decision point, without the retired sources. A point''s labels that count as proof: WHERE point = ... AND not_by_jev AND whole_point. not_by_jev is true for the operator, git, sessions, code, Claude and silence; it is false for a label by Jev or by mike''s own model (our_model), and for one whose writer is not known. Where one label per decision is wanted, take the lowest writer_rank, then the newest: the operator''s own label counts before any other, whenever it was written, and our_model after all. whole_point is false for a source that can only say right, can only say wrong, or labels only calls that are harder or easier than the rest. Answers from import-replay have no row: they name no session, so no rate may rest on them.';
