WITH past (item_id, turn_id) AS MATERIALIZED (
    :past_holds
), given AS MATERIALIZED (
    SELECT DISTINCT (g.one #>> '{}')::bigint AS id FROM jsonb_array_elements($(items)) g (one)
), selected AS MATERIALIZED (
    SELECT i.* FROM decisions.items i WHERE i.id IN (SELECT id FROM given)
), items AS MATERIALIZED (
    SELECT i.id, o.id AS opportunity_id, o.point, o.variant, i.axis, i.question_key, i.item_revision, i.target_type,
           i.options, o.first_asked_at AS decided_at, p.sources, p.text_withdrawn_at IS NULL AS text_kept,
           coalesce(p.questions -> i.question_key, asked.questions -> i.question_key) AS question,
           CASE WHEN o.point = 'lesson_audience' THEN
                    jsonb_build_object('lessons', jsonb_build_object(split_part(i.question_key, '_', 2),
                        jsonb_build_object('text', original.lesson -> 'text', 'kind', original.lesson -> 'kind',
                                           'topic', original.lesson -> 'topic')))
                ELSE coalesce(p.state, nullif(asked.state, '{}')) END AS state,
           coalesce(i.session_id, o.session_id, q.session_id, t.session_id, audience.session_id) AS session_id,
           CASE WHEN o.point = 'lesson_audience' THEN ARRAY[audience.turn_id]
           ELSE array_remove(ARRAY[i.operator_turn_id, o.operator_turn_id, q.operator_turn_id], NULL)
             || ARRAY(SELECT asked.operator_turn_id
                        FROM decisions.attempts a
                        JOIN decisions.attempt_requests l ON l.attempt_id = a.id
                        JOIN requests.requests asked ON asked.id = l.request_id
                       WHERE a.opportunity_id = o.id AND a.role = 'active' AND asked.operator_turn_id IS NOT NULL)
             || ARRAY(SELECT sent.operator_turn_id
                        FROM decisions.effects e
                        JOIN memory.supplied_items s ON e.receipt = 'supplied_item:' || s.id
                                                    AND s.decision_attempt = e.attempt_id
                        JOIN requests.requests sent ON sent.id = s.request_id
                       WHERE e.item_id = i.id AND e.status = 'delivered' AND sent.operator_turn_id IS NOT NULL)
             || ARRAY(SELECT h.turn_id FROM past h WHERE h.item_id = i.id AND o.point = 'lesson_supply')
           END AS recorded_turns,
           CASE WHEN i.question_key ~ '^(lesson|situation|step|audience)_[0-9]{1,18}$'
                THEN split_part(i.question_key, '_', 2)::bigint END AS lesson_id
      FROM selected i
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      LEFT JOIN decisions.snapshots p ON p.opportunity_id = o.id
      LEFT JOIN requests.requests q ON q.id = coalesce(i.request_id, o.request_id)
      LEFT JOIN (:audience_turns) audience ON o.point = 'lesson_audience' AND audience.item_id = i.id
      LEFT JOIN decisions.records batch ON batch.id = audience.record_id
      LEFT JOIN LATERAL (SELECT batch.state -> 'lessons' -> split_part(i.question_key, '_', 2) AS lesson) original ON true
      LEFT JOIN memory.operator_turns t ON t.id = coalesce(i.operator_turn_id, o.operator_turn_id)
      LEFT JOIN LATERAL (
           SELECT r.questions, r.state
             FROM decisions.attempts a JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
            WHERE a.opportunity_id = o.id AND a.role = 'active' ORDER BY a.asked_at LIMIT 1) asked ON true
     WHERE (o.point <> 'lesson_audience' OR audience.turn_id IS NOT NULL)
       AND NOT decisions.holds_left_out_text(o.id)
), around AS MATERIALIZED (
    SELECT i.id AS item_id, near.id AS turn_id, near.relation
      FROM items i
     CROSS JOIN LATERAL (
           SELECT u.id, 'recorded' AS relation FROM unnest(i.recorded_turns) AS u (id)
           UNION ALL
           -- A judgement of the session needs the exchanges leading up to it.
           SELECT t.id, 'history' FROM memory.operator_turns t
            WHERE i.point = 'session_judge' AND t.session_id = i.session_id
              AND t.created_at <= i.decided_at AND t.closed_at IS NOT NULL
           UNION ALL
           SELECT f.next_genuine_turn_id, 'reply' FROM memory.turn_facts f
            WHERE i.point = 'turn_judge' AND i.axis IN ('reaction', 'finds_fault')
              AND f.operator_turn_id = ANY(i.recorded_turns) AND f.next_genuine_turn_id IS NOT NULL
           UNION ALL
           (SELECT t.id, 'before' FROM memory.operator_turns t
             WHERE t.session_id = i.session_id AND t.closed_at IS NOT NULL
               AND t.created_at < coalesce((SELECT min(r.created_at) FROM memory.operator_turns r
                                             WHERE r.id = ANY (i.recorded_turns)), i.decided_at)
             ORDER BY t.created_at DESC LIMIT $(before))
           UNION ALL
           (SELECT t.id, 'later' FROM memory.operator_turns t
             WHERE t.session_id = i.session_id AND t.closed_at IS NOT NULL AND t.created_at >= i.decided_at
             ORDER BY t.created_at LIMIT $(after))) near
), turns AS MATERIALIZED (
    SELECT a.item_id, t.id AS turn_id, min(a.relation) FILTER (WHERE a.relation = 'recorded') IS NOT NULL AS is_recorded,
           min(a.relation) AS relation, t.created_at, t.closed_at, t.opened_by, f.prompt_kind,
           CASE WHEN i.point <> 'session_judge' OR decisions.is_typed_by_the_operator(t.id)
                THEN t.user_prompt END AS prompt, said.answer AS closing
      FROM around a
      JOIN items i ON i.id = a.item_id
      JOIN memory.operator_turns t ON t.id = a.turn_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      LEFT JOIN memory.turn_answers(ARRAY(SELECT DISTINCT turn_id FROM around)) said ON said.turn_id = t.id
      JOIN requests.requests first ON first.id = t.start_request_id AND first.claude_code_agent_id IS NULL
     WHERE NOT eval.is_excluded(t.session_id, t.id) AND t.session_id = i.session_id
     GROUP BY a.item_id, i.point, t.id, t.created_at, t.closed_at, t.opened_by, f.prompt_kind, t.user_prompt, said.answer
)
SELECT to_jsonb(row) FROM (
    SELECT i.id AS item_id, i.point, i.variant, i.axis, i.question_key,
           CASE i.target_type WHEN 'yes_no' THEN '["true", "false"]'::jsonb ELSE i.options END AS targets,
           i.decided_at, s.session_uuid AS session, i.lesson_id,
           lesson.revision::text <> i.item_revision AS lesson_edited_since,
           CASE WHEN $(text) THEN lesson.text END AS lesson,
           CASE WHEN $(text) AND i.text_kept THEN i.question END AS question,
           CASE WHEN $(text) AND i.text_kept THEN left(i.state::text, $(most)) END AS state,
           (SELECT jsonb_agg(jsonb_build_object(
                       'turn_id', t.turn_id, 'relation', CASE WHEN t.is_recorded THEN 'recorded' ELSE t.relation END,
                       'started_at', t.created_at, 'closed', t.closed_at IS NOT NULL, 'opened_by', t.opened_by,
                       'prompt_kind', t.prompt_kind, 'prompt_chars', length(t.prompt), 'closing_chars', length(t.closing))
                       || CASE WHEN $(text) THEN jsonb_build_object('prompt', CASE WHEN i.point = 'session_judge' THEN t.prompt ELSE left(t.prompt, $(most)) END,
                                                                    'closing', CASE WHEN i.point = 'session_judge' THEN t.closing ELSE left(t.closing, $(most)) END)
                               ELSE '{}' END ORDER BY t.created_at, t.turn_id)
              FROM turns t WHERE t.item_id = i.id) AS turns
      FROM items i
      LEFT JOIN sessions.sessions s ON s.id = i.session_id
      LEFT JOIN memory.lessons lesson ON lesson.id = i.lesson_id
     ORDER BY i.id) row;
