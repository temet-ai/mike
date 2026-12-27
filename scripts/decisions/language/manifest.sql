-- psql -v run_id=... . Read a coherent snapshot, even during an hourly refit.
BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL timezone = 'UTC';

WITH run AS (
    SELECT * FROM decisions.learning_runs WHERE id = :'run_id'::bigint
), evidence AS MATERIALIZED (
    SELECT e.*, decisions.learning_group(e.session_id) AS family
    FROM decisions.learning_evidence e JOIN run USING (point, variant, axis)
), blocked AS (
    SELECT group_key AS key FROM decisions.learning_reserved_groups
    UNION
    SELECT unnest(ARRAY[group_key, decisions.learning_group(session_id), 'item:' || item_key])
    FROM evidence WHERE role = 'test_only'
), disputed AS (
    -- Each candidate is itself in evidence and targets cannot be null. Group once
    -- over all evidence, including rows outside the run, to find any disagreement.
    SELECT x.item_key FROM evidence x CROSS JOIN run r
    GROUP BY x.item_key
    HAVING count(DISTINCT x.target) > 1
        OR bool_or(x.role <> 'fit' OR x.created_at > r.finished_at)
), usable AS MATERIALIZED (
    SELECT e.*, run.finished_at,
           e.id = ANY(run.test_ids) AND run.metrics #>> '{context_reader,selected}' = 'true' AS with_inputs,
           (substring(e.item_key FROM '(?:^|/)turn:([0-9]+)(?:/|$)'))::bigint AS original_turn,
           -- What happened in a finished turn. Each source below has its own proof, and all of
           -- them take their text from the dialogue the turn's receipt was read with.
           coalesce(e.point = 'turn_judge' AND e.axis IN ('check_happened', 'shipment_happened')
               AND (e.source, e.writer) IN (('turn_receipts_v1', 'code'), ('turn_outcomes_v1', 'code'),
                   ('turn_outcomes_read_v1', 'code'), ('session_observation_v1', 'session')), false) AS of_a_turn
    FROM evidence e CROSS JOIN run
    WHERE e.id = ANY(run.train_ids || run.calibration_ids || run.test_ids)
      AND e.role = 'fit'
      AND e.created_at <= run.finished_at
      AND decisions.learning_example_stands(e.id)
      -- Check each kind of reservation against the same set of non-null keys.
      -- An unknown family can still have a reserved group or item.
      AND e.group_key NOT IN (SELECT key FROM blocked WHERE key IS NOT NULL)
      AND (e.family IS NULL OR e.family NOT IN (SELECT key FROM blocked WHERE key IS NOT NULL))
      AND ('item:' || e.item_key) NOT IN (SELECT key FROM blocked WHERE key IS NOT NULL)
      AND e.item_key NOT IN (SELECT item_key FROM disputed)
), scope AS MATERIALIZED (
    -- The trainer draws its parts from the same rule. Ask it again here: a
    -- lesson, a turn or a receipt can have changed since the run.
    SELECT s.id FROM usable e JOIN decisions.lesson_comparison_scope s ON s.id = e.id
    WHERE e.source = 'lesson_receipt' AND s.reason IS NULL
), proven AS MATERIALIZED (
    -- Ask for the proof of every fact about a turn in the run, including one whose text
    -- cannot be verified below. The label of a receipt is its own value. The other sources
    -- only speak where the receipt left the question open, and each needs its own record.
    SELECT e.id, receipt.detail->>'dialogue_digest' AS dialogue_digest,
           e.source <> 'session_observation_v1' AND (label.state = 'unknown'
               OR (direct.id > label.id AND direct.state = 'unknown')) AS reopened,
           -- The decision named the author in its variant. One of the two records of the author
           -- has to say the same. The text is only used below when both do.
           coalesce((e.variant = 'turn_judge_stop_program_v1') IN (t.opened_by = 'launcher', f.prompt_kind = 'launcher')
                AND f.next_state IN ('resolved','none_session_settled')
                AND t.final_assistant_text <> ''
                AND t.tool_call_count > 0
                AND EXISTS (
                    SELECT FROM tools.uses u JOIN requests.requests q ON q.id = u.request_id
                    WHERE q.operator_turn_id = t.id AND u.session_id = e.session_id
                      AND q.session_id = e.session_id AND u.created_at <= t.closed_at
                      -- An outcome can rest on the calls of a subagent alone.
                      AND (e.source LIKE 'turn\_outcomes\_%' OR q.claude_code_agent_id IS NULL))
                AND receipt.writer = 'code' AND NOT receipt.withdrawn AND NOT receipt.assisted
                AND receipt.observed_at = t.closed_at AND receipt.stated_at = t.closed_at
                AND receipt.recorded_at <= e.created_at
                AND CASE e.source
                WHEN 'turn_receipts_v1' THEN
                    receipt.state = 'settled' AND t.closed_at = e.decided_at AND e.available_at = t.closed_at
                ELSE
                    receipt.state = 'unknown' AND t.closed_at <= e.decided_at
                    AND (t.closed_at = e.decided_at OR EXISTS (
                        SELECT FROM decisions.items i JOIN decisions.opportunities o ON o.id = i.opportunity_id
                        WHERE i.item_key = e.item_key AND i.axis = e.axis AND i.left_out_by IS NULL
                          AND o.point = e.point AND o.variant = e.variant AND o.origin = 'live'
                          AND o.first_asked_at = e.decided_at))
                END
                AND CASE WHEN e.source = 'session_observation_v1' THEN
                    -- A session's note about this very question. learning_example_stands has
                    -- compared the note and the words it cites with their digests.
                    e.available_at >= e.decided_at AND EXISTS (
                        SELECT FROM decisions.items i JOIN decisions.opportunities o ON o.id = i.opportunity_id
                        WHERE i.id = (substring(e.source_key FROM '^item:([0-9]+)$'))::bigint
                          AND i.item_key = e.item_key AND i.axis = e.axis AND i.left_out_by IS NULL
                          AND o.point = e.point AND o.variant = e.variant AND o.first_asked_at = e.decided_at
                          AND o.origin = 'live' AND o.mode = 'on' AND o.eligibility = 'eligible')
                    AND EXISTS (
                        SELECT FROM jsonb_to_recordset(e.origins) AS origin(kind text, id text)
                        JOIN workspace.session_notes n ON n.id::text = origin.id
                        WHERE origin.kind = 'session_note' AND n.updated_at = e.available_at)
                    AND EXISTS (
                        SELECT FROM jsonb_to_recordset(e.origins) AS origin(kind text, id text, digest text)
                        WHERE origin.kind IN ('turn', 'turn_answer') AND origin.digest ~ '^[0-9a-f]{16,}$')
                ELSE
                    e.source_key = e.item_key || '/' || e.axis AND e.ask_digest IS NOT NULL
                    AND e.available_at = greatest(t.closed_at, e.decided_at)
                    AND (direct.id > label.id AND direct.state = 'unknown') IS NOT TRUE
                    AND label.state = 'settled' AND label.value = e.target
                    AND label.writer = 'code' AND NOT label.withdrawn AND NOT label.assisted
                    AND label.observed_at = t.closed_at AND label.stated_at = t.closed_at
                    AND label.recorded_at <= e.created_at
                    AND jsonb_typeof(label.detail->'tool_uses') = 'array'
                    AND (e.target = 'false' OR jsonb_array_length(label.detail->'tool_uses') > 0)
                    AND NOT EXISTS (
                        SELECT FROM jsonb_array_elements_text(label.detail->'tool_uses') used(id)
                        WHERE NOT EXISTS (
                            SELECT FROM tools.uses u JOIN requests.requests q ON q.id = u.request_id
                            WHERE u.id = used.id::bigint AND u.session_id = e.session_id
                              AND q.operator_turn_id = t.id AND q.session_id = e.session_id
                              -- A receipt is a call of the turn itself. An outcome can be the
                              -- call of a subagent the turn started.
                              AND (e.source <> 'turn_receipts_v1' OR q.claude_code_agent_id IS NULL)
                              AND ((e.source = 'turn_receipts_v1' AND e.axis <> 'check_happened') OR EXISTS (
                                  SELECT FROM tools.results a WHERE a.tool_use_id = u.id
                                    AND a.session_id = e.session_id AND a.created_at <= t.closed_at))
                              AND u.created_at <= t.closed_at))
                END, false) AS stands
    FROM usable e
    JOIN memory.operator_turns t ON t.id = e.original_turn AND t.session_id = e.session_id
    JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.session_id = t.session_id
    LEFT JOIN LATERAL (
        SELECT o.* FROM decisions.evidence o
        WHERE o.point = e.point AND o.axis = e.axis
          AND o.item_key = e.item_key AND o.source = 'turn_receipts_v1'
          AND o.source_key = e.item_key AND o.source_version = 1
        ORDER BY o.observation DESC LIMIT 1
    ) receipt ON true
    LEFT JOIN LATERAL (
        SELECT o.* FROM decisions.evidence o
        WHERE o.point = e.point AND o.axis = e.axis
          AND o.item_key = e.item_key AND o.source = e.source
          AND o.source_key = e.item_key AND o.source_version = e.source_version
        ORDER BY o.observation DESC LIMIT 1
    ) label ON true
    LEFT JOIN LATERAL (
        SELECT o.id, o.state FROM decisions.evidence o
        WHERE e.source = 'turn_outcomes_read_v1'
          AND o.point = e.point AND o.axis = e.axis AND o.item_key = e.item_key
          AND o.source = 'turn_outcomes_v1' ORDER BY o.id DESC LIMIT 1
    ) direct ON true
    WHERE e.of_a_turn
), inputs AS (
    SELECT e.*,
           CASE WHEN e.of_a_turn OR (e.ask_digest IS NOT NULL AND e.ask IS NULL) THEN NULL
                WHEN e.source IN ('blind_check', 'blind_check_hard') THEN
                     CASE WHEN checked.text_withdrawn_at IS NULL
                          AND cardinality(checked.cut) = 0 AND cardinality(checked.missing) = 0
                          THEN blind.state END
                ELSE coalesce(e.ask->'state', exact.state, recorded.state) END AS state,
           t.id AS turn_id, t.start_request_id, t.project_id, t.closed_at, t.opened_by,
           i.item_text, i.chance, i.lesson_revision, g.revision AS receipt_revision,
           t.user_prompt AS original_prompt,
           proven.dialogue_digest,
           e.of_a_turn AND char_length(t.user_prompt) < 200 AS short_request,
           CASE WHEN e.point = 'correction_classifier' THEN blind.request_id
                WHEN e.point = 'turn_judge' AND e.axis IN ('reaction','finds_fault')
                     THEN f.next_genuine_request_id END AS reply_id,
           CASE WHEN e.source IN ('blind_check', 'blind_check_hard') THEN
                     blind.item_id IS NOT NULL AND b.answer = e.target AND b.answer <> 'unsure'
                     AND e.source = decisions.blind_source(b.is_uniform)
                     AND b.drawn_at >= e.decided_at AND b.answered_at >= b.drawn_at
                     AND b.answered_at = e.available_at AND decisions.blind_proof_stands(b.proof)
                     AND (blind.project_id IS NULL OR blind.project_id = t.project_id)
                     AND b.session_id <> e.session_id
                     AND EXISTS (
                         SELECT FROM memory.operator_turns reviewer
                         JOIN requests.requests q ON q.id = reviewer.start_request_id
                             AND q.session_id = b.session_id AND q.operator_turn_id = reviewer.id
                             AND q.human_prompt = reviewer.user_prompt AND q.claude_code_agent_id IS NULL
                         JOIN sessions.sessions s ON s.id = b.session_id AND s.project_id = reviewer.project_id
                         JOIN projects.projects p ON p.id = q.project_id AND p.id = s.project_id
                             AND p.merged_into_id IS NULL
                         WHERE reviewer.session_id = b.session_id
                           AND reviewer.id = (substring(b.proof FROM '/turn:([0-9]+)$'))::bigint)
                WHEN e.source = 'lesson_receipt' THEN EXISTS (SELECT FROM scope WHERE scope.id = e.id)
                WHEN e.source = 'lesson_applied' THEN
                     g.writer = 'session' AND g.source_key = e.source_key AND g.available_at = e.available_at
                     AND g.recorded_at <= e.created_at AND g.exposed_at <= g.available_at
                     AND g.source IN ('lesson_action_v1', 'lesson_moment_v1', 'lesson_action_v2', 'lesson_moment_v2')
                     AND EXISTS (
                         SELECT FROM requests.requests seen
                         JOIN requests.statuses st ON st.id = seen.status_id AND st.code = 'complete'
                         WHERE seen.session_id = e.session_id AND seen.created_at = g.exposed_at
                           AND seen.id >= i.request_id AND seen.claude_code_agent_id IS NULL
                           AND (seen.operator_turn_id = t.id OR seen.operator_turn_id = ANY(f.reply_window_segment_ids)))
                     AND ((g.source IN ('lesson_moment_v1', 'lesson_moment_v2') AND g.source_key = 'turn:' || t.id) OR EXISTS (
                         SELECT FROM tools.uses u
                         JOIN requests.requests q ON q.id = u.request_id AND q.session_id = u.session_id
                         WHERE u.id = (substring(g.source_key FROM '^tool:([0-9]+)$'))::bigint
                           AND u.session_id = e.session_id AND q.claude_code_agent_id IS NULL
                           AND u.created_at BETWEEN g.exposed_at AND g.available_at
                           AND (q.operator_turn_id = t.id OR q.operator_turn_id = ANY(f.reply_window_segment_ids))))
                     AND CASE WHEN e.axis = 'used' THEN
                                  g.verdict IN ('used', 'ignored') AND (g.verdict = 'used')::text = e.target
                              ELSE g.both_ways AND g.applicable::text = e.target END
                     AND (v.hand_verdict IS NULL OR
                          (g.applicable = (v.hand_verdict <> 'not_applicable')
                           AND (g.verdict IS NULL OR g.verdict = 'not_applicable'
                                OR g.verdict = CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                                    WHEN 'corrected_anyway' THEN 'ignored' ELSE v.hand_verdict END)))
                ELSE coalesce(proven.stands, false)
                END AS proof_valid,
           CASE WHEN l.embedding_model IS NOT NULL AND l.embedding IS NOT NULL
                          AND l.embedded_at IS NOT NULL AND l.text = i.item_text THEN
                    jsonb_build_object('model', l.embedding_model, 'embedded_at', l.embedded_at,
                        'texts', jsonb_build_array(l.text), 'mean', l.embedding::text)
           END AS lesson_vector
    FROM usable e
    JOIN sessions.sessions sess ON sess.id = e.session_id
        AND (sess.kind IN ('interactive','stage','unknown','codex')
             OR (e.point IN ('lesson_supply','supply_verdict') AND sess.kind = 'fleet_seat'))
    JOIN projects.projects project ON project.id = sess.project_id AND project.merged_into_id IS NULL
    LEFT JOIN proven ON proven.id = e.id
    LEFT JOIN decisions.blind_checks b ON e.source IN ('blind_check', 'blind_check_hard')
        AND b.id = (substring(e.source_key FROM '^blind_check:([0-9]+)$'))::bigint
    LEFT JOIN decisions.decided_items blind ON blind.item_id = b.item_id
        AND blind.point = e.point AND blind.variant = e.variant AND blind.axis = e.axis
        AND blind.item_key = e.item_key AND blind.session_id IS NOT DISTINCT FROM e.session_id
        AND blind.known_until <= e.decided_at AND blind.decided_at = e.decided_at
        AND blind.left_out_by IS NULL
    LEFT JOIN decisions.snapshots checked ON checked.opportunity_id = blind.opportunity_id
    LEFT JOIN memory.supplied_items i ON i.session_id = e.session_id
        AND i.id = (substring(e.item_key FROM '^supplied_item:([0-9]+)$'))::bigint
    LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
    LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
    LEFT JOIN memory.lessons l ON l.id = i.lesson_id
    LEFT JOIN requests.requests r ON r.id = i.request_id AND r.session_id = e.session_id
        AND r.created_at <= e.decided_at
    JOIN memory.operator_turns t ON t.id = coalesce(r.operator_turn_id, e.original_turn)
        AND t.session_id = e.session_id AND t.project_id = sess.project_id
        AND (t.created_at <= e.decided_at
             OR (e.point = 'lesson_supply' AND e.source = 'lesson_receipt'
                 AND t.start_request_id = r.id AND r.human_prompt = t.user_prompt
                 AND t.created_at <= e.created_at))
    JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.session_id = t.session_id
        AND (f.reclassified_at IS NULL OR f.reclassified_at <= e.created_at)
        AND ((t.opened_by = 'operator' AND f.prompt_kind = 'genuine')
             OR (t.opened_by = 'launcher' AND f.prompt_kind = 'launcher'))
    JOIN requests.requests prompt ON prompt.id = t.start_request_id
        AND prompt.session_id = t.session_id AND prompt.project_id = t.project_id
        AND prompt.operator_turn_id = t.id AND prompt.created_at <= e.decided_at
        AND prompt.claude_code_agent_id IS NULL AND prompt.human_prompt = t.user_prompt
    JOIN requests.turn_origins origin ON origin.id = prompt.turn_origin_id
        AND origin.code IN ('primary', 'primary_first')
    LEFT JOIN LATERAL (
        SELECT (array_agg(DISTINCT d.state))[1] AS state
        FROM decisions.decided_items d
        JOIN decisions.snapshots s USING (opportunity_id)
        WHERE e.ask IS NULL AND e.source = 'lesson_applied'
          AND d.point = e.point AND d.variant = e.variant AND d.axis = e.axis
          AND d.item_key = e.item_key AND d.session_id = e.session_id
          AND d.known_until <= e.decided_at AND d.decided_at = e.decided_at
          AND d.left_out_by IS NULL AND d.state IS NOT NULL
          AND s.text_withdrawn_at IS NULL AND cardinality(s.cut) = 0 AND cardinality(s.missing) = 0
        HAVING count(DISTINCT d.state) = 1
    ) exact ON true
    LEFT JOIN LATERAL (
        -- The supply reader can use the recorded verdict case from before
        -- item tracing was available. Require this exact supply and variant.
        SELECT (array_agg(d.state))[1] AS state
        FROM decisions.records d
        WHERE e.source = 'lesson_applied' AND e.ask IS NULL AND exact.state IS NULL
          AND d.point = e.point AND d.question_set = e.variant AND d.created_at = e.decided_at
          AND d.session_id = e.session_id AND d.composed #>> '{verdict,item_id}' = i.id::text
          AND d.text_withdrawn_at IS NULL
        HAVING count(*) = 1
    ) recorded ON true
    WHERE NOT eval.is_excluded(t.session_id, t.id)
      AND (e.point NOT IN ('turn_judge','correction_classifier')
           OR decisions.learning_judged_turn_stands(t.id))
      AND (e.point NOT IN ('lesson_supply','supply_verdict') OR
           (i.item_kind = 'lesson' AND i.supplied_at <= e.decided_at
            AND r.project_id = t.project_id AND r.claude_code_agent_id IS NULL
            AND f.prompt_kind_at_close = f.prompt_kind
            AND decisions.learning_origin_now('lesson', i.lesson_id::text) IS NOT NULL
            AND l.text = i.item_text AND coalesce(i.lesson_revision, 1) = l.revision
            AND l.retired_at IS NULL AND l.archived_at IS NULL AND (l.expires_at IS NULL OR l.expires_at > now())
            AND (l.project_id IS NULL OR l.project_id = t.project_id)))
), context AS MATERIALIZED (
    -- Resolve the same adjacent messages as the decision did. A removed
    -- request or reply must never be filled in from the saved model input.
    SELECT e.*, earlier.id AS earlier_id, earlier.user_prompt AS earlier_prompt,
           before.id AS before_id, later.id AS later_id, reply.id AS reply_turn
    FROM inputs e
    LEFT JOIN LATERAL (
        SELECT o.id, o.user_prompt FROM memory.operator_turns o
        WHERE (e.short_request OR e.state ? 'earlier_request') AND o.session_id = e.session_id
          AND o.start_request_id < e.start_request_id
          AND (o.opened_by IS NULL OR o.opened_by IN ('operator','launcher'))
        ORDER BY o.start_request_id DESC LIMIT 1
    ) earlier ON true
    LEFT JOIN LATERAL (
        SELECT o.id FROM memory.operator_turns o
        WHERE (e.short_request OR e.state ? 'answer_before_the_request') AND o.session_id = e.session_id
          AND o.start_request_id < e.start_request_id
        ORDER BY o.start_request_id DESC LIMIT 1
    ) before ON true
    LEFT JOIN LATERAL (
        SELECT max(o.id) AS id FROM memory.operator_turns o
        WHERE e.state ? 'assistant_last_message' AND o.session_id = e.session_id
          AND o.start_request_id BETWEEN e.start_request_id + 1 AND e.reply_id - 1
    ) later ON true
    LEFT JOIN memory.operator_turns reply ON reply.start_request_id = e.reply_id
        AND reply.session_id = e.session_id AND reply.start_request_id > e.start_request_id
        AND reply.created_at <= e.decided_at
    LEFT JOIN memory.reply_links_v link ON link.message_id = e.reply_id AND link.session_id = e.session_id
    WHERE e.proof_valid AND (
        (e.point = 'lesson_supply')
        OR (e.of_a_turn AND e.state IS NULL)
        OR (e.state IS NOT NULL
          AND (NOT e.state ? 'earlier_request' OR btrim(earlier.user_prompt) = e.state->>'earlier_request')
          AND (e.point = 'supply_verdict' OR e.original_prompt =
              e.state->>(CASE e.opened_by WHEN 'launcher' THEN 'program_request' ELSE 'operator_request' END))
          AND (e.point <> 'correction_classifier' OR
               e.item_key = 'request:' || e.reply_id || '/turn:' || e.turn_id ||
                  CASE WHEN e.state ? 'stage' THEN '/stage:' || left(encode(
                       sha256(convert_to((e.state->'stage')::text, 'UTF8')), 'hex'), 32)
                  ELSE '' END)
          AND (e.point <> 'supply_verdict' OR
               (btrim(e.original_prompt) =
                  e.state->>(CASE e.opened_by WHEN 'launcher' THEN 'program_prompt' ELSE 'operator_prompt' END)
                AND (e.opened_by = 'launcher') = (e.variant = 'supply_verdict_program_v2')
                AND e.item_text = e.state#>>'{memory,text}'))
          AND (e.axis NOT IN ('reaction','finds_fault','interjection_kind','corrects_prior_turn') OR
               (reply.id IS NOT NULL AND btrim(reply.user_prompt) =
                    e.state->>(CASE reply.opened_by WHEN 'launcher' THEN 'program_next_message'
                                                    ELSE 'operator_next_message' END)
                AND (reply.opened_by = 'launcher'
                     OR (link.turn_id = e.turn_id AND NOT link.is_open AND link.source <> 'fitted_model')))))
    )
), closings AS MATERIALIZED (
    SELECT turn_id, answer FROM memory.turn_closings(ARRAY(
        SELECT turn_id FROM context WHERE point <> 'lesson_supply'
        UNION SELECT before_id FROM context WHERE before_id IS NOT NULL
        UNION SELECT later_id FROM context WHERE later_id IS NOT NULL))
), current_inputs AS (
    SELECT e.*, own.answer, before.answer AS before_answer FROM context e
    LEFT JOIN closings own ON own.turn_id = e.turn_id
    LEFT JOIN closings before ON before.turn_id = e.before_id
    LEFT JOIN closings later ON later.turn_id = e.later_id
    WHERE (e.point = 'lesson_supply' OR
              (e.closed_at <= e.decided_at AND own.answer IS NOT NULL
               AND (e.state IS NULL OR own.answer = e.state->>(CASE e.point WHEN 'supply_verdict'
                    THEN 'final_reply' ELSE 'assistant_turn_end' END))))
      AND (e.state IS NULL OR
           ((NOT e.state ? 'answer_before_the_request' OR btrim(before.answer) = e.state->>'answer_before_the_request')
            AND (NOT e.state ? 'assistant_last_message' OR btrim(later.answer) = e.state->>'assistant_last_message')))
      AND NOT EXISTS (
          SELECT FROM unnest(ARRAY[e.earlier_id, e.before_id, e.later_id, e.reply_turn]) other(id)
          WHERE other.id IS NOT NULL AND NOT EXISTS (
              SELECT FROM memory.operator_turns t
              JOIN requests.requests q ON q.id = t.start_request_id AND q.session_id = t.session_id
                  AND q.project_id = t.project_id AND q.operator_turn_id = t.id
                  AND q.claude_code_agent_id IS NULL AND q.human_prompt = t.user_prompt
              JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.session_id = t.session_id
                  AND ((t.opened_by = 'operator' AND f.prompt_kind = 'genuine')
                       OR (t.opened_by = 'launcher' AND f.prompt_kind = 'launcher'))
              WHERE t.id = other.id AND t.session_id = e.session_id AND t.project_id = e.project_id
                AND (f.reclassified_at IS NULL OR f.reclassified_at <= e.created_at)
                AND t.created_at <= e.decided_at
                AND (t.id = e.reply_turn OR t.closed_at <= e.decided_at)
                AND NOT eval.is_excluded(t.session_id, t.id)))
), selected AS (
    SELECT e.*,
           CASE
           WHEN e.point = 'lesson_supply' THEN
               jsonb_build_object('prompt', original_prompt, 'lesson', item_text)
           WHEN e.point = 'supply_verdict' THEN
               jsonb_build_object('prompt', coalesce(state->'operator_prompt',state->'program_prompt'),
                   'lesson', state#>'{memory,text}', 'assistant_turn_end', state->'final_reply')
           WHEN e.of_a_turn THEN
               jsonb_strip_nulls(jsonb_build_object(
                   CASE WHEN e.opened_by = 'launcher' THEN 'program_request' ELSE 'operator_request' END,
                   e.original_prompt, 'assistant_turn_end', e.answer,
                   'earlier_request', nullif(btrim(e.earlier_prompt, E' \t\n\r'), ''),
                   'answer_before_the_request', nullif(btrim(e.before_answer, E' \t\n\r'), '')))
           ELSE jsonb_strip_nulls(jsonb_build_object(
               'earlier_request', state->'earlier_request',
               'answer_before_the_request', state->'answer_before_the_request',
               'operator_request', state->'operator_request',
               'program_request', state->'program_request',
               'assistant_turn_end', state->'assistant_turn_end',
               'assistant_last_message', state->'assistant_last_message',
               'operator_next_message', state->'operator_next_message',
               'program_next_message', state->'program_next_message',
               'stage', state->'stage'
           )) END AS spans
    FROM current_inputs e
), unread AS MATERIALIZED (
    -- A fact about a turn whose text the rules above do not verify. Find its neighbours
    -- as the decision did, to say why and whether the dialogue is still the same.
    SELECT e.id, e.variant, e.session_id, e.created_at, e.decided_at, t.id AS turn_id, t.project_id, t.opened_by,
           t.start_request_id, t.user_prompt, t.created_at AS opened_at,
           earlier.id AS earlier_id, earlier.user_prompt AS earlier_prompt, before.id AS before_id
    FROM usable e
    LEFT JOIN memory.operator_turns t ON t.id = e.original_turn AND t.session_id = e.session_id
    LEFT JOIN LATERAL (
        SELECT o.id, o.user_prompt FROM memory.operator_turns o
        WHERE char_length(t.user_prompt) < 200 AND o.session_id = e.session_id
          AND o.start_request_id < t.start_request_id
          AND (o.opened_by IS NULL OR o.opened_by IN ('operator','launcher'))
        ORDER BY o.start_request_id DESC LIMIT 1
    ) earlier ON true
    LEFT JOIN LATERAL (
        SELECT o.id FROM memory.operator_turns o
        WHERE char_length(t.user_prompt) < 200 AND o.session_id = e.session_id
          AND o.start_request_id < t.start_request_id
        ORDER BY o.start_request_id DESC LIMIT 1
    ) before ON true
    WHERE e.of_a_turn AND NOT EXISTS (SELECT FROM selected s WHERE s.id = e.id)
), unread_closings AS MATERIALIZED (
    SELECT turn_id, answer FROM memory.turn_closings(ARRAY(
        SELECT turn_id FROM unread WHERE turn_id IS NOT NULL
        UNION SELECT before_id FROM unread WHERE before_id IS NOT NULL))
), dialogues AS MATERIALIZED (
    -- Match the original role-labelled JSON without recovering questionnaire
    -- text or the label from the receipt. Keep changed dialogue inside Postgres.
    SELECT whole.id, encode(sha256(convert_to('{' || string_agg(
        to_json(field)::text || ':' || to_json(body)::text, ',' ORDER BY field COLLATE "C") || '}', 'UTF8')), 'hex') AS digest
    FROM (
        SELECT id, spans FROM selected WHERE of_a_turn
        UNION ALL
        -- The decision left an excluded neighbour out. One excluded since then
        -- makes the digest differ.
        SELECT u.id, jsonb_strip_nulls(jsonb_build_object(
            CASE u.variant WHEN 'turn_judge_stop_program_v1' THEN 'program_request' ELSE 'operator_request' END,
            u.user_prompt, 'assistant_turn_end', own.answer,
            'earlier_request', CASE WHEN NOT eval.is_excluded(u.session_id, u.earlier_id)
                THEN nullif(btrim(u.earlier_prompt, E' \t\n\r'), '') END,
            'answer_before_the_request', CASE WHEN NOT eval.is_excluded(u.session_id, u.before_id)
                THEN nullif(btrim(before.answer, E' \t\n\r'), '') END))
        FROM unread u
        LEFT JOIN unread_closings own ON own.turn_id = u.turn_id
        LEFT JOIN unread_closings before ON before.turn_id = u.before_id
    ) whole CROSS JOIN LATERAL jsonb_each_text(whole.spans) fields(field, body)
    GROUP BY whole.id
), verified AS MATERIALIZED (
    SELECT e.* FROM selected e LEFT JOIN dialogues d ON d.id = e.id
    WHERE NOT e.of_a_turn OR e.dialogue_digest = d.digest
), left_out AS MATERIALIZED (
    -- Every reason for each example without verified text. The reader decides which
    -- of them allow a comparison without it. No words or labels leave with them.
    SELECT s.id, ARRAY['dialogue_changed'] AS reasons FROM selected s
    WHERE s.of_a_turn AND NOT EXISTS (SELECT FROM verified v WHERE v.id = s.id)
    UNION ALL
    SELECT u.id, array_remove(ARRAY[
        CASE WHEN proven.stands IS NOT TRUE THEN
            CASE WHEN proven.reopened THEN 'label_reopened' ELSE 'receipt_unproven' END END,
        CASE WHEN (proven.dialogue_digest = d.digest) IS NOT TRUE THEN 'dialogue_changed' END,
        CASE WHEN eval.is_excluded(u.session_id, u.turn_id)
                  OR decisions.learning_judged_turn_stands(u.turn_id) IS NOT TRUE THEN 'turn_withdrawn' END,
        CASE WHEN prompt.human_prompt IS DISTINCT FROM u.user_prompt THEN 'request_changed' END,
        CASE WHEN f.reclassified_at > u.created_at THEN 'reclassified' END,
        CASE WHEN ((u.opened_by = 'operator' AND f.prompt_kind = 'genuine')
                   OR (u.opened_by = 'launcher' AND f.prompt_kind = 'launcher')) IS NOT TRUE THEN 'author_unclear' END,
        CASE WHEN (sess.project_id = u.project_id AND prompt.project_id = u.project_id
                   AND project.merged_into_id IS NULL) IS NOT TRUE THEN 'project_moved' END,
        CASE WHEN (prompt.session_id = u.session_id AND prompt.operator_turn_id = u.turn_id
                   AND prompt.claude_code_agent_id IS NULL AND origin.code IN ('primary', 'primary_first')
                   AND prompt.created_at <= u.decided_at AND u.opened_at <= u.decided_at) IS NOT TRUE
             THEN 'start_request_unclear' END], NULL) || coalesce(beside.reasons, '{}')
    FROM unread u
    LEFT JOIN proven ON proven.id = u.id
    LEFT JOIN dialogues d ON d.id = u.id
    LEFT JOIN memory.turn_facts f ON f.operator_turn_id = u.turn_id AND f.session_id = u.session_id
    LEFT JOIN requests.requests prompt ON prompt.id = u.start_request_id
    LEFT JOIN requests.turn_origins origin ON origin.id = prompt.turn_origin_id
    LEFT JOIN sessions.sessions sess ON sess.id = u.session_id
    LEFT JOIN projects.projects project ON project.id = sess.project_id
    LEFT JOIN LATERAL (
        SELECT array_agg(DISTINCT why.reason ORDER BY why.reason) AS reasons
        FROM memory.operator_turns o
        LEFT JOIN memory.turn_facts n ON n.operator_turn_id = o.id AND n.session_id = o.session_id
        LEFT JOIN requests.requests q ON q.id = o.start_request_id
        CROSS JOIN LATERAL (SELECT CASE
            WHEN eval.is_excluded(o.session_id, o.id) THEN 'previous_turn_left_out'
            WHEN (o.opened_by IN ('operator', 'launcher')) IS NOT TRUE THEN 'previous_turn_by_machine'
            WHEN n.reclassified_at > u.created_at THEN 'previous_turn_reclassified'
            WHEN (n.prompt_kind = CASE o.opened_by WHEN 'operator' THEN 'genuine' ELSE 'launcher' END) IS NOT TRUE
                THEN 'previous_turn_author_unclear'
            WHEN q.human_prompt IS DISTINCT FROM o.user_prompt THEN 'previous_request_changed'
            WHEN (q.session_id = o.session_id AND q.operator_turn_id = o.id AND q.claude_code_agent_id IS NULL
                  AND q.project_id = o.project_id AND o.project_id = u.project_id
                  AND o.created_at <= u.decided_at AND o.closed_at <= u.decided_at) IS NOT TRUE
                THEN 'previous_turn_unsettled' END) why(reason)
        WHERE o.id IN (u.earlier_id, u.before_id) AND why.reason IS NOT NULL
    ) beside ON true
), refused AS MATERIALIZED (
    -- The rest of the run, which has neither text nor a verified omission. Any of these
    -- refuses every comparison. Say why by count, so that nobody has to guess.
    SELECT why.source, why.reason, count(*) AS examples
    FROM run CROSS JOIN LATERAL unnest(run.train_ids || run.calibration_ids || run.test_ids) wanted(id)
    LEFT JOIN evidence e ON e.id = wanted.id
    LEFT JOIN usable u ON u.id = wanted.id
    CROSS JOIN LATERAL (SELECT coalesce(e.source, 'unknown') AS source, CASE
        WHEN e.id IS NULL THEN 'withdrawn_or_revised'
        WHEN u.id IS NOT NULL AND u.point = 'turn_judge' AND NOT u.of_a_turn
             AND u.source NOT IN ('blind_check', 'blind_check_hard') THEN 'source_without_a_text_proof'
        WHEN u.id IS NOT NULL THEN 'unproven_or_changed'
        WHEN e.role <> 'fit' THEN 'not_for_training'
        WHEN NOT decisions.learning_example_stands(e.id) THEN 'origin_changed'
        WHEN EXISTS (SELECT FROM blocked b WHERE b.key IN (e.group_key, e.family, 'item:' || e.item_key))
             THEN 'reserved'
        ELSE 'disputed' END AS reason) why
    WHERE NOT EXISTS (SELECT FROM verified v WHERE v.id = wanted.id)
      AND NOT EXISTS (SELECT FROM left_out l WHERE l.id = wanted.id)
    GROUP BY why.source, why.reason
), native AS (
    SELECT json_build_object('model', a.model, 'digest', a.digest) AS head
    FROM run r JOIN decisions.learning_artifacts a
      ON a.id = r.artifact_id AND (a.point, a.variant, a.axis) = (r.point, r.variant, r.axis)
    WHERE r.metrics #>> '{context_reader,selected}' = 'true'
      AND r.metrics #>> '{context_reader,encoder}' = 'embeddinggemma-768-first128-v1'
      AND a.format = 1 AND decisions.learning_artifact_stands(a.id)
      AND (SELECT count(*) FROM verified) = cardinality(r.train_ids || r.calibration_ids || r.test_ids)
), output AS (
SELECT NULL::bigint AS position, json_build_object(
    'context_head', native.head,
    'id', id, 'point', point, 'variant', variant, 'axis', axis,
    'manifest_digest', manifest_digest, 'windows', windows, 'policy', policy,
    'train_ids', train_ids, 'calibration_ids', calibration_ids, 'test_ids', test_ids,
    'reserved', cardinality(reserved_ids), 'decision', decision, 'finished_at', finished_at,
    'left_out', (SELECT coalesce(json_agg(json_build_object(
        'id', e.id, 'group_key', e.group_key, 'family', e.family, 'item_key', e.item_key,
        'decided_at', e.decided_at, 'known_at', e.known_at, 'role', e.role, 'writer', e.writer,
        'source', e.source, 'version', e.source_version, 'revision', e.revision,
        'proof_valid', coalesce(p.stands, false), 'reasons', l.reasons) ORDER BY e.id), '[]'::json)
        FROM left_out l JOIN usable e ON e.id = l.id LEFT JOIN proven p ON p.id = l.id),
    'refused', (SELECT coalesce(json_agg(json_build_object(
        'source', source, 'reason', reason, 'examples', examples) ORDER BY source, reason), '[]'::json) FROM refused)
) AS line FROM run LEFT JOIN native ON true
UNION ALL
SELECT e.id, json_build_object(
    'id', e.id, 'group_key', e.group_key, 'family', e.family, 'item_key', e.item_key,
    'decided_at', e.decided_at, 'known_at', e.known_at, 'role', e.role, 'writer', e.writer,
    'source', e.source, 'version', e.source_version, 'revision', e.revision,
    'target', e.target, 'whole_point', e.whole_point, 'spans', spans,
    'source_turn', e.turn_id, 'reply_turn', e.reply_turn, 'project', e.project_id,
    'receipt_revision', e.receipt_revision, 'lesson_revision', e.lesson_revision,
    'incumbent', CASE WHEN NOT EXISTS (
        SELECT FROM decisions.items i JOIN decisions.attempt_answers w ON w.item_id = i.id
        WHERE i.item_key = e.item_key AND i.axis = e.axis AND w.method = 'learned' AND w.decides
          AND e.decided_at >= (SELECT min(a.activated_at) FROM decisions.learning_activations a
                WHERE a.point = e.point AND a.variant = e.variant AND a.axis = e.axis)
    ) THEN e.incumbent END,
    'chance', CASE WHEN e.point = 'lesson_supply' THEN e.chance END,
    'proof_valid', e.proof_valid, 'replays', historical.replays,
    'context_inputs', CASE WHEN native.head IS NOT NULL AND e.with_inputs THEN e.features END,
    'vectors', coalesce(vectors.by_role::jsonb, '{}'::jsonb)
        || CASE WHEN e.lesson_vector IS NULL THEN '{}'::jsonb
                ELSE jsonb_build_object('lesson', e.lesson_vector) END
) FROM verified e LEFT JOIN native ON true
LEFT JOIN LATERAL (
    -- Historical comparisons only. Separate each answerer and compose version.
    SELECT json_object_agg(model, answer) AS replays
    FROM decisions.learning_replays p
    WHERE p.example_id = e.id AND p.answered_at <= e.finished_at AND p.answer IS NOT NULL
) historical ON true
LEFT JOIN LATERAL (
    -- A reply can have been embedded later. Its text must match the frozen
    -- next message exactly and identify just one subsequent turn.
    WITH roles AS (
        SELECT t.id, r.code AS role
        FROM memory.operator_turns t CROSS JOIN (VALUES ('prompt'), ('assistant')) r(code)
        -- Only a direct comparison can use embeddings. A benchmark with
        -- omissions compares the language readers on the same verified text.
        WHERE NOT EXISTS (SELECT FROM left_out)
          AND t.id = e.turn_id AND t.session_id = e.session_id
          AND (r.code = 'prompt' OR e.point <> 'lesson_supply')
        UNION ALL
        SELECT e.reply_turn, 'reply' WHERE e.reply_turn IS NOT NULL AND NOT EXISTS (SELECT FROM left_out)
    )
    SELECT json_object_agg(role, chunks) AS by_role FROM (
        SELECT role, json_build_object(
            'texts', array_agg(c.chunk_text ORDER BY c.chunk_idx),
            'model', min(c.embedding_model), 'embedded_at', max(c.embedded_at),
            'mean', avg(c.chunk_embedding)::text
        ) AS chunks
        FROM roles r JOIN memory.operator_turn_chunks c ON c.turn_id = r.id
        JOIN memory.chunk_roles k ON k.id = c.chunk_role_id
            AND k.code = CASE WHEN role = 'reply' THEN 'prompt' ELSE role END
        GROUP BY role
        HAVING count(DISTINCT c.embedding_model) = 1 AND count(*) = count(c.embedding_model)
           AND count(*) = count(c.chunk_embedding) AND count(*) = count(c.embedded_at)
           AND count(*) = count(DISTINCT c.chunk_idx)
           AND min(c.chunk_idx) = 0 AND max(c.chunk_idx) + 1 = count(*)
           -- Do not return chunks that contain words absent from the verified
           -- input. The reader also checks exact boundaries before vector use.
           AND regexp_replace(string_agg(c.chunk_text, '' ORDER BY c.chunk_idx), '[[:space:]]', '', 'g') =
               regexp_replace(CASE role
                   WHEN 'prompt' THEN coalesce(e.spans->>'prompt', e.spans->>'operator_request', e.spans->>'program_request')
                   WHEN 'assistant' THEN e.spans->>'assistant_turn_end'
                   ELSE coalesce(e.spans->>'operator_next_message', e.spans->>'program_next_message')
               END, '[[:space:]]', '', 'g')
    ) parts
) vectors ON true
)
SELECT line FROM output ORDER BY position NULLS FIRST;
COMMIT;
