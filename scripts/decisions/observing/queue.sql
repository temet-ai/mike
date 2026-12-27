WITH past (item_id, turn_id) AS MATERIALIZED (
    SELECT item_id, turn_id FROM (:past_holds) h(item_id, turn_id)
     WHERE $(point) = 'lesson_supply' OR $(kept_back)
), observed AS MATERIALIZED (
    SELECT (g.one #>> '{}')::bigint AS item_id FROM jsonb_array_elements($(observed)) g (one)
), wanted AS MATERIALIZED (
    SELECT i.id, o.id AS opportunity_id, o.point, o.variant, i.axis, i.question_key, i.item_key, i.item_revision,
           i.target_type, i.options, o.first_asked_at AS decided_at,
           coalesce(i.session_id, o.session_id, t.session_id, q.session_id, audience.session_id) AS session_id,
           coalesce(audience.turn_id, i.operator_turn_id, o.operator_turn_id) AS turn_id, q.operator_turn_id AS request_turn_id
      FROM decisions.opportunities o
      JOIN decisions.items i ON i.opportunity_id = o.id
      JOIN decisions.snapshots p ON p.opportunity_id = o.id AND p.text_withdrawn_at IS NULL
      LEFT JOIN requests.requests q ON q.id = coalesce(i.request_id, o.request_id)
      LEFT JOIN (:audience_turns) audience ON o.point = 'lesson_audience' AND audience.item_id = i.id
      LEFT JOIN memory.operator_turns t ON t.id = coalesce(i.operator_turn_id, o.operator_turn_id)
     WHERE o.point = $(point)
       AND (o.point <> 'lesson_audience' OR audience.turn_id IS NOT NULL)
       AND o.first_asked_at >= now() - make_interval(days => $(days))
       AND o.mode = 'on' AND o.eligibility = 'eligible' AND i.left_out_by IS NULL
       AND ((o.origin = 'live' AND (p.features ? i.question_key OR
             (o.variant = 'lesson_supply_v5' AND i.axis = 'situation_*' AND EXISTS (
               SELECT 1 FROM decisions.attempts a
                 JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
                WHERE a.opportunity_id = o.id AND a.role = 'active' AND r.point = o.point
                  AND r.session_id = o.session_id AND r.text_withdrawn_at IS NULL
                  AND r.questions ? i.question_key AND jsonb_typeof(r.state) = 'object'
                  AND r.state <> '{}' HAVING count(DISTINCT r.state) = 1))))
            OR (o.point = 'lesson_supply' AND i.id IN (SELECT item_id FROM past)))
       AND i.target_type IN ('yes_no', 'choice')
       AND ($(axis) IS NULL OR i.axis = $(axis))
       AND ($(variant) IS NULL OR o.variant = $(variant))
       AND i.id NOT IN (SELECT item_id FROM observed)
       AND EXISTS (SELECT 1 FROM decisions.attempts a WHERE a.opportunity_id = o.id AND a.role = 'active')
), recorded AS MATERIALIZED (
    SELECT w.id, w.turn_id FROM wanted w WHERE w.turn_id IS NOT NULL
    UNION
    SELECT w.id, w.request_turn_id FROM wanted w WHERE w.request_turn_id IS NOT NULL
    UNION
    -- IS TRUE keeps this a membership lookup even when the planner expects a single wanted item.
    SELECT p.item_id, p.turn_id FROM past p
     WHERE $(point) = 'lesson_supply' AND (p.item_id IN (SELECT id FROM wanted)) IS TRUE
    UNION
    SELECT w.id, asked.operator_turn_id
      FROM wanted w
      JOIN decisions.attempts a ON a.opportunity_id = w.opportunity_id AND a.role = 'active'
      JOIN decisions.attempt_requests l ON l.attempt_id = a.id
      JOIN requests.requests asked ON asked.id = l.request_id AND asked.operator_turn_id IS NOT NULL
    UNION
    SELECT w.id, sent.operator_turn_id
      FROM wanted w
      JOIN decisions.effects e ON e.item_id = w.id AND e.status = 'delivered'
      JOIN memory.supplied_items s ON e.receipt = 'supplied_item:' || s.id AND s.decision_attempt = e.attempt_id
      JOIN requests.requests sent ON sent.id = s.request_id AND sent.operator_turn_id IS NOT NULL
), linked AS MATERIALIZED (
    SELECT r.id, r.turn_id, 'recorded' AS relation FROM recorded r
      JOIN wanted w ON w.id = r.id
     WHERE w.point <> 'lesson_audience' OR r.turn_id = w.turn_id
    UNION ALL
    SELECT w.id, f.next_genuine_turn_id, 'the_reply'
      FROM wanted w
      JOIN memory.turn_facts f ON f.operator_turn_id = w.turn_id AND f.next_genuine_turn_id IS NOT NULL
     WHERE w.point = 'turn_judge' AND w.axis IN ('reaction', 'finds_fault')
       AND NOT EXISTS (SELECT 1 FROM memory.turn_facts also
                        WHERE also.session_id = f.session_id AND also.operator_turn_id <> f.operator_turn_id
                          AND also.next_genuine_turn_id = f.next_genuine_turn_id)
    UNION ALL
    SELECT w.id, after.id, 'first_after_the_decision'
      FROM wanted w
     CROSS JOIN LATERAL (
           SELECT t.id
             FROM memory.operator_turns t JOIN requests.requests r ON r.id = t.start_request_id
            WHERE t.session_id = w.session_id AND t.created_at >= w.decided_at
              AND t.created_at < w.decided_at + interval '2 minutes' AND r.created_at > w.decided_at
            ORDER BY t.created_at LIMIT 1) after
     WHERE $(unlinked) AND w.id NOT IN (SELECT id FROM recorded)
), finished AS MATERIALIZED (
    SELECT l.id, l.relation, t.id AS turn_id, t.session_id, t.created_at AS started_at, t.opened_by, f.prompt_kind,
           t.user_prompt ~ '\S' AND t.opened_by = 'operator' AND f.prompt_kind = 'genuine'
             AND NOT sessions.is_driven_by_a_program(s.launcher, s.cwd) AS has_prompt,
           l.relation <> 'the_reply' AND t.final_assistant_text ~ '\S' AND f.stop_request_id IS NOT NULL AS has_closing
      FROM (SELECT id, turn_id, max(relation) AS relation FROM linked GROUP BY id, turn_id) l
      JOIN memory.operator_turns t ON t.id = l.turn_id AND t.closed_at IS NOT NULL
      JOIN sessions.sessions s ON s.id = t.session_id
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      JOIN requests.requests r ON r.id = t.start_request_id AND r.claude_code_agent_id IS NULL
      JOIN wanted w ON w.id = l.id
     WHERE (w.point <> 'turn_judge' OR w.axis NOT IN ('reaction', 'finds_fault')
            OR (l.relation = 'the_reply' AND t.opened_by = 'operator' AND f.prompt_kind = 'genuine'))
       AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                        WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL
                          AND (x.operator_turn_id IS NULL OR x.operator_turn_id = t.id))
), eligible AS MATERIALIZED (
    SELECT w.*, s.session_uuid, s.kind AS session_kind,
           CASE WHEN w.question_key ~ '^(lesson|situation|step|audience)_[0-9]{1,18}$'
                THEN split_part(w.question_key, '_', 2)::bigint END AS lesson_id,
           hashint8extended(w.id, $(seed)) AS draw
      FROM wanted w
      JOIN sessions.sessions s ON s.id = w.session_id
     WHERE ($(session) IS NULL OR s.session_uuid = $(session)::uuid)
       AND ($(anywhere) OR s.session_uuid = $(author)::uuid
            OR s.project_id = (SELECT a.project_id FROM sessions.sessions a
                                WHERE a.session_uuid = $(author)::uuid AND a.project_id <> projects.sentinel_id()))
       AND NOT (w.point IN ('turn_judge', 'correction_classifier', 'session_judge', 'directive', 'prod_detect')
                AND sessions.is_driven_by_a_program(s.launcher, s.cwd))
       AND NOT EXISTS (SELECT 1 FROM decisions.learning_reserved_groups r
                        WHERE r.group_key = decisions.learning_group(s.id))
       AND NOT EXISTS (SELECT 1 FROM decisions.evidence e
                        WHERE e.point = w.point AND e.axis = w.axis AND e.item_key = w.item_key
                          AND e.state = 'settled' AND NOT e.withdrawn AND NOT e.assisted
                          AND e.writer IN ('operator', 'git', 'session', 'code')
                          AND NOT EXISTS (SELECT 1 FROM decisions.evidence newer WHERE newer.supersedes_id = e.id))
       AND NOT EXISTS (SELECT 1 FROM decisions.learning_evidence x
                        WHERE x.point = w.point AND x.variant = w.variant AND x.axis = w.axis
                          AND x.item_key = w.item_key AND x.source <> 'session_observation_v1')
       AND NOT EXISTS (SELECT 1 FROM decisions.effects f
                        JOIN memory.supplied_items m ON m.decision_attempt = f.attempt_id AND f.receipt = 'supplied_item:' || m.id
                        JOIN decisions.lesson_receipts r ON r.supplied_item_id = m.id
                       WHERE w.point = 'lesson_supply' AND f.item_id = w.id AND f.status = 'delivered'
                         AND r.both_ways AND r.applicable IS NOT NULL)
       AND NOT EXISTS (SELECT 1 FROM decisions.lesson_candidate_receipts c
                        WHERE c.item_id = w.id AND c.applicable IS NOT NULL)
       AND ($(kept_back) IS NOT TRUE OR w.id IN (SELECT h.item_id FROM decisions.lesson_holds h)
            OR w.id IN (SELECT item_id FROM past))
), scoped AS MATERIALIZED (
    SELECT f.* FROM finished f
     WHERE (f.id, f.session_id) IN (SELECT id, session_id FROM eligible)
), citable AS (
    SELECT f.id, f.relation, f.turn_id, f.session_id, f.started_at, f.opened_by, f.prompt_kind, f.has_prompt,
           coalesce(said.answer ~ '\S', false) AS has_closing
      FROM scoped f
      -- A reply can also close a different item. Keep that turn eligible even if the
      -- other item is already settled, and only read closings this queue can cite.
      LEFT JOIN memory.turn_answers(ARRAY(
          SELECT turn_id FROM scoped
          INTERSECT SELECT turn_id FROM finished WHERE has_closing)) said ON said.turn_id = f.turn_id
), citations AS MATERIALIZED (
    SELECT c.id, c.session_id,
           jsonb_agg(jsonb_build_object(
               'turn_id', c.turn_id, 'relation', c.relation, 'opened_by', c.opened_by, 'prompt_kind', c.prompt_kind,
               'started_at', c.started_at,
               'basis', to_jsonb(array_remove(ARRAY[CASE WHEN c.has_prompt THEN 'prompt' END,
                                                    CASE WHEN c.has_closing THEN 'closing' END], NULL)))
               ORDER BY c.turn_id) AS cite
      FROM citable c
     WHERE c.has_prompt OR c.has_closing
     GROUP BY c.id, c.session_id
), spread AS (
    SELECT o.*, c.cite, row_number() OVER (PARTITION BY o.session_id ORDER BY o.draw, o.id) AS nth,
           count(*) OVER () AS waiting
      FROM eligible o JOIN citations c ON c.id = o.id AND c.session_id = o.session_id
), drawn AS MATERIALIZED (
    SELECT * FROM spread WHERE nth <= $(per_session) ORDER BY draw, id LIMIT $(most)
)
SELECT to_jsonb(row) FROM (
    SELECT d.id AS item_id, d.point, d.variant, d.axis, d.question_key,
           CASE d.target_type WHEN 'yes_no' THEN '["true", "false"]'::jsonb ELSE d.options END AS targets,
           d.decided_at, d.session_uuid AS session, d.session_kind, d.waiting,
           d.lesson_id, related.id AS paired_item_id, related.question_key AS paired_question,
           lesson.revision::text <> d.item_revision AS lesson_edited_since,
           d.cite
      FROM drawn d
      LEFT JOIN memory.lessons lesson ON lesson.id = d.lesson_id
      LEFT JOIN decisions.items related ON d.point = 'lesson_supply' AND related.opportunity_id = d.opportunity_id
        AND related.left_out_by IS NULL AND related.question_key = CASE d.axis
            WHEN 'lesson_*' THEN 'situation_' || d.lesson_id WHEN 'situation_*' THEN 'lesson_' || d.lesson_id END
     ORDER BY d.draw, d.id) row;
