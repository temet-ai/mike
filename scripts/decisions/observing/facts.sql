WITH past (item_id, turn_id) AS MATERIALIZED (
    :past_holds
), given AS MATERIALIZED (
    SELECT g.n, g.author, g.item_id, g.turn_id
      FROM jsonb_to_recordset($(observations)) AS g (n integer, author uuid, item_id bigint, turn_id bigint)
), selected AS MATERIALIZED (
    SELECT i.* FROM decisions.items i WHERE i.id IN (SELECT item_id FROM given)
), items AS MATERIALIZED (
    SELECT i.id, o.point, o.variant, i.axis, i.question_key, i.item_key, i.target_type, i.options,
           i.left_out_by, o.id AS opportunity_id, o.origin, o.mode, o.eligibility, o.first_asked_at AS decided_at,
           p.text_withdrawn_at IS NULL AND (coalesce(p.features ? i.question_key, false)
             OR (o.variant = 'lesson_supply_v5' AND i.axis = 'situation_*' AND EXISTS (
                 SELECT 1 FROM decisions.attempts a
                   JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
                  WHERE a.opportunity_id = o.id AND a.role = 'active' AND r.point = o.point
                    AND r.session_id = o.session_id AND r.text_withdrawn_at IS NULL
                    AND r.questions ? i.question_key AND jsonb_typeof(r.state) = 'object'
                    AND r.state <> '{}' HAVING count(DISTINCT r.state) = 1))) AS has_inputs,
           coalesce(i.session_id, own.session_id, o.session_id, t.session_id, q.session_id, audience.session_id) AS session_id,
           q.session_id AS request_session_id, coalesce(i.operator_turn_id, o.operator_turn_id) AS about_turn_id,
           EXISTS (SELECT 1 FROM decisions.attempts a WHERE a.opportunity_id = o.id AND a.role = 'active') AS was_asked,
           CASE WHEN o.point = 'lesson_audience' THEN ARRAY[audience.turn_id]
           ELSE array_remove(ARRAY[coalesce(i.operator_turn_id, o.operator_turn_id), q.operator_turn_id], NULL)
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
           o.point = 'lesson_supply' AND i.id IN (SELECT item_id FROM past) AS is_past_hold
      FROM selected i
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      LEFT JOIN decisions.snapshots p ON p.opportunity_id = o.id
      LEFT JOIN requests.requests q ON q.id = coalesce(i.request_id, o.request_id)
      LEFT JOIN (:audience_turns) audience ON o.point = 'lesson_audience' AND audience.item_id = i.id
      LEFT JOIN memory.operator_turns own ON own.id = i.operator_turn_id
      LEFT JOIN memory.operator_turns t ON t.id = coalesce(i.operator_turn_id, o.operator_turn_id)
     WHERE (o.point <> 'lesson_audience' OR audience.turn_id IS NOT NULL)
), mismatched AS MATERIALIZED (
    SELECT i.id FROM items i WHERE i.request_session_id <> i.session_id
    UNION
    SELECT i.id
      FROM items i
     CROSS JOIN LATERAL unnest(i.recorded_turns) AS l (turn_id)
      LEFT JOIN memory.operator_turns t ON t.id = l.turn_id AND t.session_id = i.session_id
     WHERE t.id IS NULL OR eval.is_excluded(t.session_id, t.id)
), recorded_until AS MATERIALIZED (
    SELECT i.id, max(r.created_at) AS began_at
      FROM items i
     CROSS JOIN LATERAL unnest(i.recorded_turns) AS l (turn_id)
      JOIN memory.operator_turns t ON t.id = l.turn_id
      JOIN requests.requests r ON r.id = t.start_request_id
     GROUP BY i.id
), left_out AS MATERIALIZED (
    SELECT f.id FROM decisions.made_from_left_out(ARRAY(SELECT DISTINCT opportunity_id FROM items)) AS f (id)
), sessions_read AS MATERIALIZED (
    SELECT s.id, s.session_uuid, s.project_id, s.project_id = projects.sentinel_id() AS is_unplaced,
           eval.is_excluded(s.id, NULL) AS is_excluded,
           EXISTS (SELECT 1 FROM decisions.learning_reserved_groups r
                    WHERE r.group_key = decisions.learning_group(s.id)) AS is_reserved
      FROM sessions.sessions s
     WHERE s.id IN (SELECT session_id FROM items
                    UNION SELECT t.session_id FROM memory.operator_turns t WHERE t.id IN (SELECT turn_id FROM given))
), turns AS MATERIALIZED (
    SELECT t.id, t.session_id, r.created_at AS began_at, t.closed_at, t.opened_by, f.prompt_kind,
           least(t.closed_at, coalesce(e.completed_at, e.created_at)) AS worked_until,
           t.user_prompt ~ '\S' AND decisions.is_typed_by_the_operator(t.id) AS has_prompt,
           said.answer ~ '\S' AS has_closing,
           r.claude_code_agent_id IS NOT NULL AS is_subagent, eval.is_excluded(t.session_id, t.id) AS is_excluded
      FROM memory.operator_turns t
      JOIN requests.requests r ON r.id = t.start_request_id
      JOIN requests.requests e ON e.id = t.end_request_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      LEFT JOIN memory.turn_answers(ARRAY(SELECT DISTINCT turn_id FROM given)) said ON said.turn_id = t.id
     WHERE t.id IN (SELECT turn_id FROM given)
), proven AS MATERIALIZED (
    SELECT DISTINCT i.id, e.value
      FROM items i
      JOIN decisions.evidence e ON e.point = i.point AND e.axis = i.axis AND e.item_key = i.item_key
     WHERE e.state = 'settled' AND NOT e.withdrawn AND NOT e.assisted
       AND e.writer IN ('operator', 'git', 'session', 'code')
       AND e.source <> 'session_observation_v1'
       AND NOT EXISTS (SELECT 1 FROM decisions.evidence later WHERE later.supersedes_id = e.id)
    UNION
    SELECT i.id, x.target
      FROM items i
      JOIN decisions.learning_evidence x ON x.point = i.point AND x.variant = i.variant
                                        AND x.axis = i.axis AND x.item_key = i.item_key
     WHERE x.source <> 'session_observation_v1'
    UNION
    SELECT i.id, r.applicable::text FROM items i
      JOIN decisions.effects f ON f.item_id = i.id AND f.status = 'delivered'
      JOIN memory.supplied_items m ON m.decision_attempt = f.attempt_id AND f.receipt = 'supplied_item:' || m.id
      JOIN decisions.lesson_receipts r ON r.supplied_item_id = m.id
     WHERE i.point = 'lesson_supply' AND r.both_ways AND r.applicable IS NOT NULL
    UNION
    SELECT i.id, c.applicable::text
      FROM items i JOIN decisions.lesson_candidate_receipts c ON c.item_id = i.id WHERE c.applicable IS NOT NULL
), settled AS (
    SELECT id, count(DISTINCT value) AS answers, min(value) AS value FROM proven GROUP BY id
)
SELECT to_jsonb(row) FROM (
    SELECT g.n,
           a.id IS NOT NULL AS author_known,
           a.id IS NOT NULL AND NOT decisions.learning_unknown_turn_stands(a.id) AS author_excluded,
           t.id IS NOT NULL AS turn_found,
           ts.session_uuid AS session, t.closed_at IS NOT NULL AS turn_closed, t.opened_by, t.prompt_kind,
           coalesce(t.has_prompt, false) AS has_prompt, coalesce(t.has_closing, false) AS has_closing,
           t.is_subagent, t.is_excluded AS turn_excluded,
           a.id = ts.id OR (a.project_id = ts.project_id AND NOT ts.is_unplaced) AS same_project,
           g.item_id IS NULL OR i.id IS NOT NULL AS item_found,
           i.point, i.variant, i.axis, i.question_key, i.target_type, i.options, i.left_out_by, i.origin, i.mode,
           i.eligibility, i.has_inputs, i.decided_at, i.session_id IS NOT NULL AS has_session,
           t.session_id = i.session_id AS same_session, coalesce(t.id = ANY (i.recorded_turns), false) AS is_recorded,
           coalesce(t.began_at > greatest(i.decided_at, u.began_at), false) AS starts_later,
           coalesce(cardinality(i.recorded_turns) = 0 AND i.decided_at BETWEEN t.began_at AND t.worked_until
                    AND NOT EXISTS (
                          SELECT 1
                            FROM memory.operator_turns other JOIN requests.requests r ON r.id = other.start_request_id
                           WHERE other.session_id = t.session_id AND other.id <> t.id AND r.created_at > t.began_at
                             AND r.created_at <= i.decided_at + interval '5 seconds'), false) AS was_at_work,
           coalesce(i.point = 'turn_judge' AND i.axis IN ('reaction', 'finds_fault') AND EXISTS (
                          SELECT 1
                            FROM memory.turn_facts f
                           WHERE f.operator_turn_id = i.about_turn_id AND f.next_genuine_turn_id = t.id
                             AND NOT EXISTS (
                                   SELECT 1 FROM memory.turn_facts also
                                    WHERE also.session_id = f.session_id AND also.operator_turn_id <> f.operator_turn_id
                                      AND also.next_genuine_turn_id = f.next_genuine_turn_id)), false) AS is_the_reply,
           i.was_asked, i.is_past_hold,
           EXISTS (SELECT 1 FROM left_out l WHERE l.id = i.opportunity_id) OR coalesce(ss.is_excluded, false)
             AS item_excluded,
           i.session_id IS NOT NULL AND EXISTS (SELECT 1 FROM mismatched m WHERE m.id = i.id) AS is_mismatched,
           coalesce(ss.is_reserved, false) AS is_reserved,
           s.id IS NOT NULL AS is_settled, CASE WHEN s.answers = 1 THEN s.value END AS settled_as
      FROM given g
      LEFT JOIN sessions.sessions a ON a.session_uuid = g.author
      LEFT JOIN turns t ON t.id = g.turn_id
      LEFT JOIN sessions_read ts ON ts.id = t.session_id
      LEFT JOIN items i ON i.id = g.item_id
      LEFT JOIN sessions_read ss ON ss.id = i.session_id
      LEFT JOIN recorded_until u ON u.id = i.id
      LEFT JOIN settled s ON s.id = i.id
     ORDER BY g.n) row;
