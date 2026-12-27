-- #718: which receipts of supplied lessons a comparison of readers may use, and why not the others.
--
-- The lesson selector learns from every receipt that stands. The readers it is compared with see only the
-- prompt and the lesson, so they need a prompt that a person or launcher wrote, and a lesson that still
-- says and covers the same. The trainer drew its parts without that rule, and one such example made the
-- whole comparison unavailable. The trainer and scripts/decisions/language/manifest.sql now both read it here.
--
-- One row per example. A check that cannot be answered counts as failed. Conflicting labels, reserved groups
-- and the times of a run belong to the reader of this view: they need the other examples or the run.
SET LOCAL lock_timeout = '2s';

CREATE VIEW decisions.lesson_comparison_scope AS
SELECT e.id,
       CASE
       WHEN decisions.learning_example_stands(e.id) IS NOT TRUE THEN 'source_withdrawn'
       WHEN (sess.kind IN ('interactive', 'stage', 'unknown', 'codex', 'fleet_seat')
             AND project.id IS NOT NULL AND project.merged_into_id IS NULL) IS NOT TRUE THEN 'session_out_of_scope'
       WHEN (e.group_key = decisions.learning_group(e.session_id)) IS NOT TRUE THEN 'session_family_changed'
       WHEN (i.item_kind = 'lesson' AND i.supplied_at <= e.decided_at) IS NOT TRUE THEN 'supply_changed'
       WHEN (r.project_id = t.project_id AND r.claude_code_agent_id IS NULL
             AND f.operator_turn_id IS NOT NULL) IS NOT TRUE THEN 'turn_unknown'
       WHEN eval.is_excluded(t.session_id, t.id) IS NOT FALSE THEN 'turn_left_out'
       WHEN (f.prompt_kind_at_close = f.prompt_kind) IS NOT TRUE THEN 'prompt_reclassified'
       WHEN ((t.opened_by = 'operator' AND f.prompt_kind = 'genuine')
             OR (t.opened_by = 'launcher' AND f.prompt_kind = 'launcher')) IS NOT TRUE THEN 'prompt_origin'
       WHEN (f.reclassified_at IS NULL OR f.reclassified_at <= e.created_at) IS NOT TRUE THEN 'turn_facts_changed'
       WHEN (prompt.id IS NOT NULL AND origin.code IN ('primary', 'primary_first')) IS NOT TRUE
           THEN 'prompt_changed'
       WHEN (l.text = i.item_text AND coalesce(i.lesson_revision, 1) = l.revision
             AND decisions.learning_origin_now('lesson', i.lesson_id::text) IS NOT NULL) IS NOT TRUE
           THEN 'lesson_changed'
       WHEN (l.retired_at IS NULL AND l.archived_at IS NULL
             AND (l.expires_at IS NULL OR l.expires_at > now())) IS NOT TRUE THEN 'lesson_retired'
       WHEN (l.project_id IS NULL OR l.project_id = t.project_id) IS NOT TRUE THEN 'lesson_of_another_project'
       WHEN (i.route <> 'standing' AND i.supplied_at = e.decided_at
             AND i.chosen_by IS DISTINCT FROM 'step' AND i.given_at IS DISTINCT FROM 'step'
             AND NOT EXISTS (SELECT FROM decisions.lesson_draws d
                              WHERE d.attempt_id = i.decision_attempt AND d.lesson_id = i.lesson_id
                                AND d.stage = 'match')
             AND (i.decision_known OR (i.decision_known IS NULL
                  AND (coalesce(i.chance, 1) >= 1 OR i.decision_attempt IS NOT NULL)))
             AND (i.chance IS NULL OR (i.chance > 0 AND i.chance <= 1))) IS NOT TRUE THEN 'supply_not_a_choice'
       WHEN (g.writer = 'session' AND g.source_key = e.source_key AND g.available_at = e.available_at
             AND g.recorded_at <= e.created_at AND g.exposed_at <= g.available_at
             AND g.source IN ('lesson_action_v1', 'lesson_moment_v1')
             AND EXISTS (
                 SELECT FROM requests.requests seen
                 JOIN requests.statuses st ON st.id = seen.status_id AND st.code = 'complete'
                 WHERE seen.session_id = e.session_id AND seen.created_at = g.exposed_at
                   AND seen.id >= i.request_id AND seen.claude_code_agent_id IS NULL
                   AND (seen.operator_turn_id = t.id OR seen.operator_turn_id = ANY(f.reply_window_segment_ids)))
             AND ((g.source = 'lesson_moment_v1' AND g.source_key = 'turn:' || t.id) OR EXISTS (
                 SELECT FROM tools.uses u
                 JOIN requests.requests q ON q.id = u.request_id AND q.session_id = u.session_id
                 WHERE u.id = (substring(g.source_key FROM '^tool:([0-9]+)$'))::bigint
                   AND u.session_id = e.session_id AND q.claude_code_agent_id IS NULL
                   AND u.created_at BETWEEN g.exposed_at AND g.available_at
                   AND (q.operator_turn_id = t.id OR q.operator_turn_id = ANY(f.reply_window_segment_ids)))))
            IS NOT TRUE THEN 'receipt_unproven'
       WHEN (CASE WHEN e.axis = 'used' THEN
                      g.verdict IN ('used', 'ignored') AND (g.verdict = 'used')::text = e.target
                  ELSE g.both_ways AND g.applicable::text = e.target END
             AND (v.hand_verdict IS NULL OR
                  (g.applicable = (v.hand_verdict <> 'not_applicable')
                   AND (g.verdict IS NULL OR g.verdict = 'not_applicable'
                        OR g.verdict = CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                            WHEN 'corrected_anyway' THEN 'ignored' ELSE v.hand_verdict END))))
            IS NOT TRUE THEN 'receipt_disputed'
       END AS reason
  FROM decisions.learning_evidence e
  LEFT JOIN sessions.sessions sess ON sess.id = e.session_id
  LEFT JOIN projects.projects project ON project.id = sess.project_id
  LEFT JOIN memory.supplied_items i ON i.session_id = e.session_id
       AND i.id = (substring(e.item_key FROM '^supplied_item:([0-9]+)$'))::bigint
  LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  LEFT JOIN memory.lessons l ON l.id = i.lesson_id
  LEFT JOIN requests.requests r ON r.id = i.request_id AND r.session_id = e.session_id
       AND r.created_at <= e.decided_at
  LEFT JOIN memory.operator_turns t ON t.id = r.operator_turn_id AND t.session_id = e.session_id
       AND t.project_id = sess.project_id AND t.created_at <= e.decided_at
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.session_id = t.session_id
  LEFT JOIN requests.requests prompt ON prompt.id = t.start_request_id
       AND prompt.session_id = t.session_id AND prompt.project_id = t.project_id
       AND prompt.operator_turn_id = t.id AND prompt.created_at <= e.decided_at
       AND prompt.claude_code_agent_id IS NULL AND prompt.human_prompt = t.user_prompt
  LEFT JOIN requests.turn_origins origin ON origin.id = prompt.turn_origin_id
 WHERE e.point = 'lesson_supply' AND e.variant = 'lesson_selection_v1' AND e.source = 'lesson_receipt';

COMMENT ON VIEW decisions.lesson_comparison_scope IS
    'One row for each receipt example of lesson_selection_v1 that counts now. reason NULL: a comparison of readers may use it. Otherwise the first check it fails. An example that is not here may not be used. Read again at the time of use, because a lesson, a turn or a receipt can change after a run was drawn.';
